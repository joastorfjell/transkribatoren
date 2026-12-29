//! Dekoding av lyd- og videofiler til 16 kHz mono, og omsampling.

use crate::RATE;
use anyhow::{anyhow, bail, Context, Result};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{probe::Hint, FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Strømmende omsampler (vindusvektet sinc med ferdigregnede faser) fra vilkårlig rate til 16 kHz.
pub struct Omsampler {
    opp: usize,
    ned: usize,
    lengde: usize,
    filter: Vec<f32>, // opp * lengde
    buf: Vec<f32>,
    pos: usize,
    fase: usize,
}

impl Omsampler {
    pub fn ny(inn: u32) -> Self {
        fn gcd(a: usize, b: usize) -> usize {
            if b == 0 { a } else { gcd(b, a % b) }
        }
        let (i, u) = (inn.max(1) as usize, RATE as usize);
        let g = gcd(i, u);
        let (opp, ned) = (u / g, i / g);
        let forhold = (u as f64 / i as f64).min(1.0);
        let halv = (16.0 / forhold).ceil() as usize;
        let lengde = 2 * halv;
        let kutt = forhold * 0.94;
        let mut filter = Vec::with_capacity(opp * lengde);
        for f in 0..opp {
            let brok = f as f64 / opp as f64;
            let rad: Vec<f64> = (0..lengde)
                .map(|j| {
                    let x = j as f64 - halv as f64 - brok;
                    let sinc = if x.abs() < 1e-9 {
                        1.0
                    } else {
                        let a = std::f64::consts::PI * kutt * x;
                        a.sin() / a
                    };
                    let v = (x / (halv as f64 + 1.0)).clamp(-1.0, 1.0);
                    sinc * (std::f64::consts::FRAC_PI_2 * v).cos().powi(2)
                })
                .collect();
            let sum: f64 = rad.iter().sum();
            filter.extend(rad.iter().map(|v| (v / sum) as f32));
        }
        Self { opp, ned, lengde, filter, buf: vec![0.0; halv], pos: 0, fase: 0 }
    }

    pub fn mat(&mut self, inn: &[f32], ut: &mut Vec<f32>) {
        if self.opp == self.ned {
            ut.extend_from_slice(inn);
            return;
        }
        self.buf.extend_from_slice(inn);
        while self.pos + self.lengde <= self.buf.len() {
            let f = &self.filter[self.fase * self.lengde..][..self.lengde];
            let x = &self.buf[self.pos..][..self.lengde];
            ut.push(f.iter().zip(x).map(|(a, b)| a * b).sum());
            self.fase += self.ned;
            self.pos += self.fase / self.opp;
            self.fase %= self.opp;
        }
        let kast = self.pos.min(self.buf.len());
        self.buf.drain(..kast);
        self.pos -= kast;
    }

    /// Tømmer filterhalen når kilden er slutt.
    pub fn avslutt(&mut self, ut: &mut Vec<f32>) {
        if self.opp != self.ned {
            self.mat(&vec![0.0; self.lengde / 2], ut);
        }
    }
}

/// Blander flettede kanaler til mono.
pub fn til_mono(flettet: &[f32], kanaler: usize, ut: &mut Vec<f32>) {
    let k = kanaler.max(1);
    ut.extend(flettet.chunks_exact(k).map(|c| c.iter().sum::<f32>() / k as f32));
}

/// Leser en lyd- eller videofil. `fremdrift` får 0..1.
pub fn les_fil(sti: &Path, mut fremdrift: impl FnMut(f32)) -> Result<Vec<f32>> {
    let lyd = match dekod(sti, &mut fremdrift) {
        Ok(l) => l,
        // Sjeldne formater (WMA, AVI ...): bruk ffmpeg dersom brukeren har det installert.
        Err(e) => les_med_ffmpeg(sti).map_err(|f| {
            anyhow!("Kunne ikke lese lyden i filen: {e}. Forsøkte også ffmpeg: {f}")
        })?,
    };
    if lyd.is_empty() {
        bail!("Filen inneholder ingen lyd.");
    }
    fremdrift(1.0);
    Ok(lyd)
}

fn dekod(sti: &Path, fremdrift: &mut impl FnMut(f32)) -> Result<Vec<f32>> {
    let fil = File::open(sti).context("filen kan ikke åpnes")?;
    let mss = MediaSourceStream::new(Box::new(fil), Default::default());
    let mut hint = Hint::new();
    if let Some(e) = sti.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .context("ukjent filformat")?;
    let spor = format.default_track(TrackType::Audio).ok_or_else(|| anyhow!("ingen lydspor"))?;
    let id = spor.id;
    let antall = spor.num_frames;
    let par = spor
        .codec_params
        .as_ref()
        .and_then(|c| c.audio())
        .ok_or_else(|| anyhow!("lydsporet mangler kodek-informasjon"))?;

    let mut register = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut register);
    register.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
    let mut dekoder = register
        .make_audio_decoder(par, &AudioDecoderOptions::default())
        .context("lydkodeken støttes ikke")?;

    let mut ut = Vec::new();
    let (mut flettet, mut mono) = (Vec::<f32>::new(), Vec::<f32>::new());
    let mut omsampler: Option<(u32, Omsampler)> = None;
    let mut rammer = 0u64;
    let mut sist = 0.0f32;
    loop {
        let pakke = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) | Err(SymError::ResetRequired) => break,
            // Avkortede filer er vanlige (avbrutt opptak): behold det som ble lest.
            Err(e) if !ut.is_empty() => {
                eprintln!("lesing stoppet tidlig: {e}");
                break;
            }
            Err(e) => return Err(e.into()),
        };
        if pakke.track_id != id {
            continue;
        }
        let buf = match dekoder.decode(&pakke) {
            Ok(b) => b,
            Err(SymError::DecodeError(_)) | Err(SymError::IoError(_)) => continue,
            Err(e) => return Err(e.into()),
        };
        let (rate, kanaler) = (buf.spec().rate(), buf.spec().channels().count());
        flettet.resize(buf.samples_interleaved(), 0.0);
        buf.copy_to_slice_interleaved(&mut flettet);
        mono.clear();
        til_mono(&flettet, kanaler, &mut mono);
        rammer += mono.len() as u64;
        if omsampler.as_ref().map(|o| o.0) != Some(rate) {
            if let Some((_, mut gammel)) = omsampler.take() {
                gammel.avslutt(&mut ut);
            }
            omsampler = Some((rate, Omsampler::ny(rate)));
        }
        omsampler.as_mut().unwrap().1.mat(&mono, &mut ut);
        if let Some(n) = antall.filter(|n| *n > 0) {
            let p = (rammer as f32 / n as f32).min(0.99);
            if p - sist > 0.01 {
                sist = p;
                fremdrift(p);
            }
        }
    }
    if let Some((_, mut o)) = omsampler {
        o.avslutt(&mut ut);
    }
    if ut.is_empty() {
        bail!("ingen lyd kunne dekodes");
    }
    Ok(ut)
}

fn les_med_ffmpeg(sti: &Path) -> Result<Vec<f32>> {
    use std::process::{Command, Stdio};
    let mut k = Command::new("ffmpeg");
    k.args(["-v", "error", "-nostdin", "-i"])
        .arg(sti)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-f", "s16le", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        k.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut barn = k.spawn().map_err(|_| anyhow!("ffmpeg er ikke installert"))?;
    let mut raa = Vec::new();
    barn.stdout.take().unwrap().read_to_end(&mut raa)?;
    if !barn.wait()?.success() || raa.is_empty() {
        bail!("ffmpeg fant ingen lesbar lyd");
    }
    Ok(raa.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0).collect())
}

pub fn wav_spec() -> hound::WavSpec {
    hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    }
}

pub fn til_i16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0) as i16
}

pub fn skriv_wav(sti: &Path, lyd: &[f32]) -> Result<()> {
    let mut w = hound::WavWriter::create(sti, wav_spec())?;
    for v in lyd {
        w.write_sample(til_i16(*v))?;
    }
    w.finalize()?;
    Ok(())
}

/// Leser WAV skrevet av `skriv_wav` eller opptakeren.
pub fn les_wav(sti: &Path) -> Result<Vec<f32>> {
    let mut r = hound::WavReader::open(sti).context("lydfilen til prosjektet mangler")?;
    if r.spec() != wav_spec() {
        return les_fil(sti, |_| {});
    }
    Ok(r.samples::<i16>().map_while(|s| s.ok()).map(|s| s as f32 / 32768.0).collect())
}

#[cfg(test)]
mod test {
    use super::*;

    fn sinus(rate: u32, hz: f32, sek: f32) -> Vec<f32> {
        (0..(rate as f32 * sek) as usize)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin() * 0.5)
            .collect()
    }

    fn omsampl(rate: u32, inn: &[f32], bit: usize) -> Vec<f32> {
        let (mut o, mut ut) = (Omsampler::ny(rate), Vec::new());
        inn.chunks(bit).for_each(|c| o.mat(c, &mut ut));
        o.avslutt(&mut ut);
        ut
    }

    #[test]
    fn omsampling_bevarer_tone_og_lengde() {
        for rate in [8000, 22050, 44100, 48000, 96000] {
            let ut = omsampl(rate, &sinus(rate, 440.0, 1.0), 333);
            assert!((ut.len() as i64 - 16000).abs() <= 2, "{rate}: {}", ut.len());
            let fasit = sinus(16000, 440.0, 1.0);
            let feil = ut[500..15000].iter().zip(&fasit[500..15000]).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(feil < 0.01, "{rate}: avvik {feil}");
        }
    }

    #[test]
    fn omsampling_fjerner_toner_over_8khz() {
        let ut = omsampl(48000, &sinus(48000, 11000.0, 1.0), 480);
        let maks = ut[500..15000].iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(maks < 0.01, "aliasing {maks}");
    }

    #[test]
    fn wav_rundtur() {
        let sti = std::env::temp_dir().join(format!("transkr-{}.wav", std::process::id()));
        let inn = sinus(16000, 200.0, 0.1);
        skriv_wav(&sti, &inn).unwrap();
        let ut = les_wav(&sti).unwrap();
        std::fs::remove_file(&sti).unwrap();
        assert_eq!(ut.len(), inn.len());
        assert!(ut.iter().zip(&inn).all(|(a, b)| (a - b).abs() < 1e-3));
    }
}
