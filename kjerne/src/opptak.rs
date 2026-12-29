//! Opptak fra mikrofon og/eller lyden PC-en spiller av, blandet til én 16 kHz WAV-fil.

use crate::{lyd, RATE};
use anyhow::{anyhow, bail, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, FromSample, Sample, SampleFormat, SizedSample, Stream};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Navn på tilgjengelige mikrofoner, standardenheten først.
pub fn mikrofoner() -> Vec<String> {
    let vert = cpal::default_host();
    let mut ut: Vec<String> = vert.default_input_device().iter().filter_map(navn).collect();
    for d in vert.input_devices().into_iter().flatten() {
        if let Some(n) = navn(&d).filter(|n| !ut.contains(n)) {
            ut.push(n);
        }
    }
    ut
}

fn navn(d: &Device) -> Option<String> {
    d.description().ok().map(|b| b.name().to_string())
}

/// Buffer mellom lydkortets tråd og skriveren. Lydkort går ikke i takt med klokka, og PC-lyden
/// leverer ingenting når det er stille, så manglende lyd fylles med stillhet.
#[derive(Default)]
struct Ko {
    data: VecDeque<f32>,
    flyter: bool,
}

const FORSINKELSE: usize = RATE as usize / 5;
const MAKS_KO: usize = RATE as usize;

impl Ko {
    fn bland_inn(&mut self, ut: &mut [f32]) {
        if !self.flyter && self.data.len() >= FORSINKELSE {
            self.flyter = true;
        }
        if !self.flyter {
            return;
        }
        if self.data.len() > MAKS_KO + ut.len() {
            let kast = self.data.len() - FORSINKELSE - ut.len();
            self.data.drain(..kast);
        }
        for u in ut.iter_mut() {
            match self.data.pop_front() {
                Some(v) => *u += v,
                None => {
                    self.flyter = false;
                    break;
                }
            }
        }
    }
}

type Kilde = Arc<Mutex<Ko>>;

fn start_strom(enhet: &Device, sloyfe: bool, ko: Kilde, feil: Arc<AtomicBool>) -> Result<Stream> {
    // En utgang åpnet som inngang gir «loopback»: det som spilles av på PC-en.
    let k = if sloyfe { enhet.default_output_config() } else { enhet.default_input_config() }?;

    fn bygg<T: SizedSample>(enhet: &Device, k: cpal::StreamConfig, ko: Kilde, feil: Arc<AtomicBool>) -> Result<Stream>
    where
        f32: FromSample<T>,
    {
        let kanaler = k.channels as usize;
        let mut o = lyd::Omsampler::ny(k.sample_rate);
        let (mut f, mut mono, mut ut) = (Vec::new(), Vec::new(), Vec::new());
        Ok(enhet.build_input_stream(
            k,
            move |data: &[T], _: &_| {
                f.clear();
                mono.clear();
                ut.clear();
                f.extend(data.iter().map(|s| f32::from_sample(*s)));
                lyd::til_mono(&f, kanaler, &mut mono);
                o.mat(&mono, &mut ut);
                ko.lock().unwrap().data.extend(ut.iter());
            },
            move |e| {
                eprintln!("lydstrøm: {e}");
                if matches!(e.kind(), cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::StreamInvalidated) {
                    feil.store(true, Ordering::Relaxed);
                }
            },
            None,
        )?)
    }
    let c = k.config();
    let s = match k.sample_format() {
        SampleFormat::F32 => bygg::<f32>(enhet, c, ko, feil),
        SampleFormat::I16 => bygg::<i16>(enhet, c, ko, feil),
        SampleFormat::I32 => bygg::<i32>(enhet, c, ko, feil),
        SampleFormat::U16 => bygg::<u16>(enhet, c, ko, feil),
        f => bail!("Lydenheten bruker et format som ikke støttes ({f})"),
    }?;
    s.play()?;
    Ok(s)
}

pub struct Opptak {
    stopp: Arc<AtomicBool>,
    niva: Arc<AtomicU32>,
    brutt: Arc<AtomicBool>,
    traad: Option<JoinHandle<Result<f32>>>,
    pub start: Instant,
}

impl Opptak {
    /// `mikrofon`: navn, eller `None` for å bare ta opp PC-lyden.
    pub fn start(fil: &Path, mikrofon: Option<String>, pc_lyd: bool) -> Result<Self> {
        if mikrofon.is_none() && !pc_lyd {
            bail!("Velg mikrofon, PC-lyd eller begge.");
        }
        let (stopp, niva, brutt) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let (klar, vent) = mpsc::channel();
        let fil: PathBuf = fil.into();
        let (s, n, b) = (stopp.clone(), niva.clone(), brutt.clone());
        // Strømmene må leve i én og samme tråd.
        let traad = std::thread::spawn(move || {
            let apne = || -> Result<_> {
                let vert = cpal::default_host();
                let mut kilder = Vec::new();
                if let Some(m) = mikrofon {
                    let d = vert
                        .input_devices()?
                        .find(|d| navn(d).as_deref() == Some(&m))
                        .or_else(|| vert.default_input_device())
                        .ok_or_else(|| anyhow!("Fant ingen mikrofon."))?;
                    let ko = Kilde::default();
                    kilder.push((start_strom(&d, false, ko.clone(), b.clone())?, ko));
                }
                if pc_lyd {
                    let d = vert.default_output_device().ok_or_else(|| anyhow!("Fant ingen lydutgang."))?;
                    let ko = Kilde::default();
                    kilder.push((start_strom(&d, true, ko.clone(), b.clone())?, ko));
                }
                Ok((kilder, hound::WavWriter::create(&fil, lyd::wav_spec())?))
            };
            let (kilder, mut w) = match apne() {
                Ok(x) => {
                    let _ = klar.send(Ok(()));
                    x
                }
                Err(e) => {
                    let _ = klar.send(Err(e));
                    return Ok(0.0);
                }
            };
            let t0 = Instant::now();
            let (mut skrevet, mut sikret) = (0usize, Instant::now());
            let mut buf = Vec::new();
            loop {
                let slutt = s.load(Ordering::Relaxed);
                let mal = (t0.elapsed().as_secs_f64() * RATE as f64) as usize;
                buf.clear();
                buf.resize(mal.saturating_sub(skrevet), 0.0f32);
                for (_, ko) in &kilder {
                    ko.lock().unwrap().bland_inn(&mut buf);
                }
                let mut topp = 0.0f32;
                for v in &buf {
                    topp = topp.max(v.abs());
                    w.write_sample(lyd::til_i16(*v))?;
                }
                skrevet = skrevet.max(mal);
                n.store(topp.min(1.0).to_bits(), Ordering::Relaxed);
                if slutt {
                    break;
                }
                // Oppdater filhodet jevnlig, så et krasj ikke koster hele opptaket.
                if sikret.elapsed() > Duration::from_secs(5) {
                    w.flush()?;
                    sikret = Instant::now();
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            w.finalize()?;
            Ok(skrevet as f32 / RATE as f32)
        });
        vent.recv().map_err(|_| anyhow!("Opptakeren startet ikke."))??;
        Ok(Self { stopp, niva, brutt, traad: Some(traad), start: Instant::now() })
    }

    /// Toppnivå 0..1 siden forrige måling.
    pub fn niva(&self) -> f32 {
        f32::from_bits(self.niva.load(Ordering::Relaxed))
    }

    /// Sant dersom en lydenhet er koblet fra under opptaket.
    pub fn brutt(&self) -> bool {
        self.brutt.load(Ordering::Relaxed)
    }

    /// Stopper og returnerer lengden i sekunder.
    pub fn stopp(mut self) -> Result<f32> {
        self.stopp.store(true, Ordering::Relaxed);
        self.traad.take().unwrap().join().map_err(|_| anyhow!("Opptakstråden krasjet"))?
    }
}

impl Drop for Opptak {
    fn drop(&mut self) {
        self.stopp.store(true, Ordering::Relaxed);
        if let Some(t) = self.traad.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn ko_fyller_stillhet_og_begrenser_forsinkelse() {
        let mut k = Ko::default();
        let mut ut = vec![0.0; 800];
        k.data.extend(vec![0.5; 100]);
        k.bland_inn(&mut ut);
        assert!(ut.iter().all(|v| *v == 0.0), "venter til det er litt å gå på");
        k.data.extend(vec![0.5; FORSINKELSE]);
        k.bland_inn(&mut ut);
        assert!(ut.iter().all(|v| *v == 0.5));
        k.data.extend(vec![0.5; 3 * MAKS_KO]);
        k.bland_inn(&mut ut);
        assert!(k.data.len() <= FORSINKELSE);
        k.data.truncate(10);
        let mut ut = vec![0.0; 800];
        k.bland_inn(&mut ut);
        assert_eq!((ut[9], ut[10], k.flyter), (0.5, 0.0, false));
    }
}
