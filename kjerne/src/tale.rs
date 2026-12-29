//! Talegjenkjenning: finn tale (Silero VAD), del i biter på under 30 s, kjør Whisper på hver bit.

use crate::{ordbok::Ordbok, prosjekt::Ord, RATE};
use anyhow::{anyhow, bail, Result};
use std::ffi::c_void;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperVadContext,
    WhisperVadContextParams, WhisperVadParams,
};

const MAKS_BIT: f32 = 28.0;
/// Whisper kutter forhåndskonteksten til halve tekstvinduet (224 tokens).
const MAKS_LEDETEKST: usize = 220;

/// Må kalles før noe annet i whisper.cpp. Slår av Vulkan hvis maskinen mangler driveren,
/// slik at programmet faller tilbake til prosessoren i stedet for å krasje.
pub fn forbered() {
    use std::sync::Once;
    static EN: Once = Once::new();
    EN.call_once(|| {
        #[cfg(all(windows, feature = "vulkan"))]
        unsafe {
            use windows_sys::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
            let navn: Vec<u16> = "vulkan-1.dll\0".encode_utf16().collect();
            if LoadLibraryExW(navn.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32).is_null() {
                std::env::set_var("GGML_DISABLE_VULKAN", "1");
            }
        }
        if std::env::var_os("TRANSKR_LOGG").is_none() {
            whisper_rs::install_logging_hooks();
        }
    });
}

/// Navnet på GPU-en som brukes, om noen.
pub fn gpu() -> Option<String> {
    forbered();
    #[cfg(feature = "vulkan")]
    {
        if std::env::var_os("GGML_DISABLE_VULKAN").is_some() {
            return None;
        }
        return whisper_rs::vulkan::list_devices().into_iter().next().map(|d| d.name);
    }
    #[cfg(all(feature = "metal", not(feature = "vulkan")))]
    return Some("Apple GPU".into());
    #[allow(unreachable_code)]
    None
}

/// En bit lyd satt sammen av talestykker. `deler` = (start i biten, start i opptaket, lengde), i sampler.
struct Bit {
    lyd: Vec<f32>,
    deler: Vec<(usize, usize, usize)>,
}

impl Bit {
    /// Tid i biten → tid i opptaket.
    fn opptakstid(&self, t: f32) -> f32 {
        let s = (t.max(0.0) * RATE as f32) as usize;
        let d = self.deler.iter().rev().find(|d| d.0 <= s).unwrap_or(&self.deler[0]);
        (d.1 + s.saturating_sub(d.0).min(d.2)) as f32 / RATE as f32
    }
}

/// Pakker talesegmenter (sekunder) i biter. Lange pauser kortes ned: de koster tid og får
/// Whisper til å dikte.
fn pakk(lyd: &[f32], tale: &[(f32, f32)]) -> Vec<Bit> {
    let r = RATE as f32;
    let maks = (MAKS_BIT * r) as usize;
    let stille = RATE as usize / 2;
    let mut biter: Vec<Bit> = Vec::new();
    for &(a, b) in tale {
        let mut fra = ((a * r) as usize).min(lyd.len());
        let slutt = ((b * r) as usize).min(lyd.len());
        while fra < slutt {
            let til = slutt.min(fra + maks);
            let n = til - fra;
            let plass = biter.last().map_or(false, |x| x.lyd.len() + stille * 2 + n <= maks);
            if !plass {
                biter.push(Bit { lyd: Vec::new(), deler: Vec::new() });
            }
            let x = biter.last_mut().unwrap();
            let forrige = x.deler.last().map(|d| d.1 + d.2);
            match forrige {
                Some(e) if fra >= e && fra - e <= stille * 2 => {
                    x.lyd.extend_from_slice(&lyd[e..til]);
                    x.deler.last_mut().unwrap().2 += til - e;
                }
                _ => {
                    if forrige.is_some() {
                        x.lyd.resize(x.lyd.len() + stille, 0.0);
                    }
                    x.deler.push((x.lyd.len(), fra, n));
                    x.lyd.extend_from_slice(&lyd[fra..til]);
                }
            }
            fra = til;
        }
    }
    biter
}

fn finn_tale(vad: &Path, lyd: &[f32], traader: i32) -> Result<Vec<(f32, f32)>> {
    let mut cp = WhisperVadContextParams::default();
    cp.set_n_threads(traader);
    cp.set_use_gpu(false);
    let mut ctx = WhisperVadContext::new(&vad.to_string_lossy(), cp)
        .map_err(|e| anyhow!("Fant ikke talemodellen (silero-vad): {e}"))?;
    let mut p = WhisperVadParams::new();
    p.set_threshold(0.4);
    p.set_min_silence_duration(250);
    p.set_max_speech_duration(MAKS_BIT - 2.0);
    p.set_speech_pad(150);
    let lengde = lyd.len() as f32 / RATE as f32;
    let mut ut: Vec<(f32, f32)> = Vec::new();
    for s in ctx.segments_from_samples(p, lyd).map_err(|e| anyhow!("Talesøk feilet: {e}"))? {
        let a = (s.start / 100.0).clamp(0.0, lengde).max(ut.last().map_or(0.0, |x| x.1));
        let b = (s.end / 100.0).min(lengde);
        if b > a {
            ut.push((a, b));
        }
    }
    Ok(ut)
}

pub struct Valg<'a> {
    pub modell: &'a Path,
    pub vad: &'a Path,
    /// "no", "nn", "en" eller "auto".
    pub sprak: &'a str,
    pub ordbok: Option<&'a Ordbok>,
    pub bruk_gpu: bool,
}

unsafe extern "C" fn skal_avbryte(data: *mut c_void) -> bool {
    (*(data as *const AtomicBool)).load(Ordering::Relaxed)
}

/// Transkriberer 16 kHz mono. `fremdrift` får andel ferdig og teksten fra siste bit.
pub fn transkriber(
    lyd: &[f32],
    v: &Valg,
    avbryt: &AtomicBool,
    mut fremdrift: impl FnMut(f32, &str),
) -> Result<Vec<Ord>> {
    forbered();
    let traader = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8) as i32;
    let biter = pakk(lyd, &finn_tale(v.vad, lyd, traader)?);
    if biter.is_empty() {
        return Ok(vec![]);
    }

    let mut cp = WhisperContextParameters::default();
    cp.use_gpu(v.bruk_gpu).flash_attn(true);
    let ctx = WhisperContext::new_with_params(v.modell, cp)
        .map_err(|e| anyhow!("Kunne ikke laste språkmodellen {}: {e}", v.modell.display()))?;
    let teller = |s: &str| ctx.tokenize(s, 4096).map_or(usize::MAX - 1, |t| t.len());
    let ledetekst = v.ordbok.map(|o| o.ledetekst(MAKS_LEDETEKST, teller).0).unwrap_or_default();
    let mut tilstand = ctx.create_state().map_err(|e| anyhow!("Ikke nok minne til modellen: {e}"))?;
    let eot = ctx.token_eot();
    let total: usize = biter.iter().map(|b| b.lyd.len()).sum();
    let mut gjort = 0;
    let mut alle: Vec<Ord> = Vec::new();
    fremdrift(0.0, "");

    for bit in &biter {
        let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 5 });
        p.set_n_threads(traader);
        p.set_language(Some(v.sprak));
        p.set_no_context(true);
        p.set_token_timestamps(true);
        p.set_suppress_nst(true);
        p.set_print_progress(false);
        p.set_print_special(false);
        p.set_print_realtime(false);
        p.set_print_timestamps(false);
        if !ledetekst.is_empty() {
            p.set_initial_prompt(&ledetekst);
        }
        // SAFETY: `avbryt` lever lenger enn kallet til `full`.
        unsafe {
            p.set_abort_callback(Some(skal_avbryte));
            p.set_abort_callback_user_data(avbryt as *const AtomicBool as *mut c_void);
        }
        // whisper.cpp hopper over lyd kortere enn ett sekund.
        let mut lydbit = bit.lyd.clone();
        lydbit.resize(lydbit.len().max(RATE as usize * 11 / 10), 0.0);
        let svar = tilstand.full(p, &lydbit);
        if avbryt.load(Ordering::Relaxed) {
            bail!("Avbrutt");
        }
        svar.map_err(|e| anyhow!("Transkriberingen feilet: {e}"))?;

        let fra = alle.len();
        for seg in tilstand.as_iter() {
            // Ord bygges av bytes: ett tegn kan være delt over to tokens.
            let mut ord: Vec<(Vec<u8>, f32, f32, f32)> = Vec::new();
            for i in 0..seg.n_tokens() {
                let Some(tok) = seg.get_token(i) else { continue };
                if tok.token_id() >= eot {
                    continue;
                }
                let (Ok(b), d) = (tok.to_bytes(), tok.token_data()) else { continue };
                let (t0, t1) = (d.t0 as f32 / 100.0, d.t1 as f32 / 100.0);
                match ord.last_mut() {
                    Some(o) if !b.starts_with(b" ") => {
                        o.0.extend_from_slice(b);
                        o.2 = t1;
                        o.3 = o.3.min(d.p);
                    }
                    _ => ord.push((b.to_vec(), t0, t1, d.p)),
                }
            }
            let snitt = ord.iter().map(|o| o.3).sum::<f32>() / ord.len().max(1) as f32;
            if seg.no_speech_probability() > 0.8 && snitt < 0.4 {
                continue; // sannsynlig oppdiktet tekst over støy
            }
            for (b, t0, t1, p) in ord {
                let t = String::from_utf8_lossy(&b).trim().to_string();
                if t.is_empty() {
                    continue;
                }
                let gulv = alle.last().map_or(0.0, |o| o.start);
                let start = bit.opptakstid(t0).max(gulv);
                let slutt = bit.opptakstid(t1).max(start + 0.02);
                alle.push(Ord { t, start, slutt, p, ..Default::default() });
            }
        }
        gjort += bit.lyd.len();
        let siste = alle[fra..].iter().map(|o| o.t.as_str()).collect::<Vec<_>>().join(" ");
        fremdrift(gjort as f32 / total as f32, &siste);
    }
    Ok(match v.ordbok {
        Some(o) => o.rett(alle),
        None => alle,
    })
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn biter_holder_grensen_og_tidene_stemmer() {
        let lyd = vec![0.1; RATE as usize * 200];
        let tale = [(1.0, 5.0), (5.5, 9.0), (60.0, 70.0), (70.2, 96.0), (100.0, 160.0)];
        let biter = pakk(&lyd, &tale);
        assert!(biter.iter().all(|b| b.lyd.len() <= (MAKS_BIT * RATE as f32) as usize));
        let b = &biter[0];
        assert!((b.opptakstid(0.0) - 1.0).abs() < 0.01);
        assert!((b.opptakstid(5.0) - 6.0).abs() < 0.01); // kort pause beholdes
        assert!((b.opptakstid(8.5) - 60.0).abs() < 0.01); // lang pause: 0,5 s i stedet for 51 s
        // All tale skal være med nøyaktig én gang.
        let dekket: usize = biter.iter().flat_map(|b| &b.deler).map(|d| d.2).sum();
        let fasit = 8.0 + 10.0 + 25.8 + 60.0;
        assert!((dekket as f32 / RATE as f32 - fasit).abs() < 0.3, "{}", dekket as f32 / RATE as f32);
    }
}
