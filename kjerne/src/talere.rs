//! Talerskilling: hvem snakker når, og hvilke ord tilhører hvem.

use crate::prosjekt::{Ord, Ytring};
use anyhow::{anyhow, Result};
use sherpa_onnx::{
    FastClusteringConfig, OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig,
    OfflineSpeakerSegmentationModelConfig, OfflineSpeakerSegmentationPyannoteModelConfig,
    SpeakerEmbeddingExtractorConfig,
};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tur {
    pub start: f32,
    pub slutt: f32,
    pub taler: usize,
}

/// Målt på stortingsdebatt med fasit (6 min, 5 hovedtalere) og fire korte klipp: 0,7 ga riktig
/// antall talere oftest. Lavere deler én stemme i flere, høyere slår sammen ulike stemmer.
pub const TERSKEL: f32 = 0.7;
/// Vindusskritt i segmenteringen. 0,4 var like presist som standardverdien 0,1, men mye raskere.
const SKRITT: f32 = 0.4;

/// `antall`: kjent antall talere, eller `None` for å la programmet anslå det.
pub fn finn_turer(
    lyd: &[f32],
    segmentering: &Path,
    stemme: &Path,
    antall: Option<u32>,
    terskel: f32,
    mut fremdrift: impl FnMut(f32),
) -> Result<Vec<Tur>> {
    let traader = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 6) as i32;
    let tekst = |p: &Path| Some(p.to_string_lossy().into_owned());
    let cfg = OfflineSpeakerDiarizationConfig {
        segmentation: OfflineSpeakerSegmentationModelConfig {
            pyannote: OfflineSpeakerSegmentationPyannoteModelConfig { model: tekst(segmentering), window_shift_ratio: SKRITT },
            num_threads: traader,
            ..Default::default()
        },
        embedding: SpeakerEmbeddingExtractorConfig { model: tekst(stemme), num_threads: traader, ..Default::default() },
        clustering: FastClusteringConfig {
            num_clusters: antall.map_or(-1, |n| n as i32),
            threshold: terskel,
            ..Default::default()
        },
        min_duration_on: 0.2,
        min_duration_off: 0.4,
    };
    let d = OfflineSpeakerDiarization::create(&cfg).ok_or_else(|| anyhow!("Kunne ikke laste talermodellene."))?;
    let res = d.process_with_callback(lyd, |i, n| fremdrift(i as f32 / n.max(1) as f32));
    Ok(res.map_or(vec![], |r| {
        r.sort_by_start_time()
            .into_iter()
            .map(|s| Tur { start: s.start, slutt: s.end, taler: s.speaker.max(0) as usize })
            .collect()
    }))
}

/// Fordeler ordene på talere og samler dem i ytringer. Returnerer også antall talere.
pub fn fordel(ord: Vec<Ord>, turer: &[Tur]) -> (Vec<Ytring>, usize) {
    if ord.is_empty() {
        return (vec![], 0);
    }
    let mut hvem: Vec<usize> = ord.iter().map(|o| taler_for(o, turer)).collect();
    jevn(&ord, &mut hvem);

    // Nummerer talerne i den rekkefølgen de først snakker.
    let mut nr: Vec<usize> = Vec::new();
    for h in &mut hvem {
        *h = nr.iter().position(|x| x == h).unwrap_or_else(|| {
            nr.push(*h);
            nr.len() - 1
        });
    }

    let mut ut: Vec<Ytring> = Vec::new();
    for (o, t) in ord.into_iter().zip(hvem) {
        let ny = match ut.last() {
            None => true,
            Some(y) => {
                let s = y.ord.last().unwrap();
                let pause = o.start - s.slutt;
                y.taler != t || pause > 3.0 || (setningsslutt(s) && (pause > 1.2 || y.ord.len() > 50))
            }
        };
        if ny {
            ut.push(Ytring { taler: t, ord: vec![] });
        }
        ut.last_mut().unwrap().ord.push(o);
    }
    (ut, nr.len())
}

fn setningsslutt(o: &Ord) -> bool {
    o.t.trim_end_matches(['"', '»', ')']).ends_with(['.', '?', '!', '…'])
}

/// Taleren som overlapper ordet mest, ellers den som er nærmest i tid.
fn taler_for(o: &Ord, turer: &[Tur]) -> usize {
    let overlapp = |t: &Tur| o.slutt.min(t.slutt) - o.start.max(t.start); // negativ = avstand
    turer.iter().max_by(|a, b| overlapp(a).total_cmp(&overlapp(b))).map_or(0, |t| t.taler)
}

/// Ordtidene er unøyaktige på tideler, så talerbytter flyttes til nærmeste setningsslutt,
/// og enkeltord midt i en annens setning tilhører den som snakker.
fn jevn(ord: &[Ord], hvem: &mut [usize]) {
    let n = ord.len();
    for i in 1..n.saturating_sub(1) {
        let inni = hvem[i - 1] == hvem[i + 1] && hvem[i] != hvem[i - 1];
        if inni && !(setningsslutt(&ord[i - 1]) && setningsslutt(&ord[i])) {
            hvem[i] = hvem[i - 1];
        }
    }
    let mut i = 1;
    while i < n {
        if hvem[i] == hvem[i - 1] || setningsslutt(&ord[i - 1]) {
            i += 1;
            continue;
        }
        let (foer, etter) = (hvem[i - 1], hvem[i]);
        let mut neste = i + 1;
        for avst in 1..=3usize {
            // Bakover: slutten av forrige setning ligger like før byttet.
            if i > avst && setningsslutt(&ord[i - avst - 1]) && hvem[i - avst..i].iter().all(|h| *h == foer) {
                hvem[i - avst..i].fill(etter);
                break;
            }
            // Fremover: forrige taler får fullføre setningen.
            let j = i + avst;
            if j < n && setningsslutt(&ord[j - 1]) && hvem[i..j].iter().all(|h| *h == etter) {
                hvem[i..j].fill(foer);
                neste = j;
                break;
            }
        }
        i = neste.max(i + 1);
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn ord(s: &str) -> Vec<Ord> {
        s.split(' ')
            .enumerate()
            .map(|(i, t)| Ord { t: t.into(), start: i as f32, slutt: i as f32 + 0.9, p: 1.0, ..Default::default() })
            .collect()
    }
    fn tur(start: f32, slutt: f32, taler: usize) -> Tur {
        Tur { start, slutt, taler }
    }
    fn vis(y: &[Ytring]) -> Vec<(usize, String)> {
        y.iter().map(|y| (y.taler, y.tekst())).collect()
    }

    #[test]
    fn bytte_flyttes_til_setningsslutt() {
        // Byttet er målt ett ord for tidlig og ett for sent.
        for grense in [2.0, 4.0] {
            let (y, n) = fordel(ord("Hei på deg. Hallo der du."), &[tur(0.0, grense, 7), tur(grense, 9.0, 3)]);
            assert_eq!(vis(&y), [(0, "Hei på deg.".into()), (1, "Hallo der du.".into())], "{grense}");
            assert_eq!(n, 2);
        }
    }

    #[test]
    fn enkeltord_midt_i_setning_slukes_men_korte_svar_beholdes() {
        let (y, _) = fordel(ord("Vi må ta det nå."), &[tur(0.0, 2.0, 0), tur(2.0, 3.0, 1), tur(3.0, 9.0, 0)]);
        assert_eq!(y.len(), 1);
        let (y, _) = fordel(ord("Skal vi? Ja. Da gjør vi det."), &[tur(0.0, 2.0, 0), tur(2.0, 3.0, 1), tur(3.0, 9.0, 0)]);
        assert_eq!(vis(&y)[1], (1, "Ja.".into()));
    }

    #[test]
    fn uten_turer_blir_det_en_taler() {
        let (y, n) = fordel(ord("Bare meg her."), &[]);
        assert_eq!((y.len(), n), (1, 1));
        assert_eq!(fordel(vec![], &[]).1, 0);
    }
}
