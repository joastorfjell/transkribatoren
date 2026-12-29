//! Hele løpet: talegjenkjenning og talerskilling side om side, og sammenslåing.

use crate::{ordbok::Ordbok, prosjekt::Ytring, tale, talere, RATE};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;

pub struct Modeller {
    pub mappe: PathBuf,
}

impl Modeller {
    pub fn vad(&self) -> PathBuf {
        self.mappe.join("silero-vad.bin")
    }
    pub fn segmentering(&self) -> PathBuf {
        self.mappe.join("talere-segmentering.onnx")
    }
    pub fn stemme(&self) -> PathBuf {
        self.mappe.join("talere-stemme.onnx")
    }
}

/// Alle Whisper-modeller (ggml `.bin`) i mappen, størst først.
pub fn sprakmodeller(mappe: &Path) -> Vec<PathBuf> {
    let mut ut: Vec<(u64, PathBuf)> = std::fs::read_dir(mappe)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| {
            let n = f.file_name().to_string_lossy().to_lowercase();
            n.ends_with(".bin") && !n.contains("silero")
        })
        .map(|f| (f.metadata().map_or(0, |m| m.len()), f.path()))
        .collect();
    ut.sort_by(|a, b| b.cmp(a));
    ut.into_iter().map(|x| x.1).collect()
}

#[derive(Clone, Debug, Deserialize)]
pub struct Innstillinger {
    pub sprak: String,
    /// 0 = finn ut selv, 1 = ikke skill talere.
    pub antall_talere: u32,
    pub bruk_gpu: bool,
    /// Høyere verdi gir færre talere når antallet skal anslås.
    #[serde(default = "standardterskel")]
    pub terskel: f32,
}

fn standardterskel() -> f32 {
    talere::TERSKEL
}

#[derive(Clone, Debug, Serialize)]
pub struct Fremdrift {
    pub tale: f32,
    pub talere: f32,
    /// Ny tekst siden sist.
    pub tekst: String,
}

pub fn kjor(
    lyd: &[f32],
    modell: &Path,
    m: &Modeller,
    ordbok: Option<&Ordbok>,
    inn: &Innstillinger,
    avbryt: &AtomicBool,
    mut meld: impl FnMut(Fremdrift),
) -> Result<(Vec<Ytring>, usize)> {
    enum Nytt {
        Tale(f32, String),
        Talere(f32),
    }
    let (send, motta) = mpsc::channel();
    let send2 = send.clone();
    let skill = inn.antall_talere != 1 && lyd.len() > RATE as usize;
    std::thread::scope(|s| {
        let tekst = s.spawn(move || {
            let v = tale::Valg { modell, vad: &m.vad(), sprak: &inn.sprak, ordbok, bruk_gpu: inn.bruk_gpu };
            tale::transkriber(lyd, &v, avbryt, |p, t| {
                let _ = send.send(Nytt::Tale(p, t.to_string()));
            })
        });
        let turer = s.spawn(move || {
            if !skill {
                let _ = send2.send(Nytt::Talere(1.0));
                return Ok(vec![]);
            }
            let antall = (inn.antall_talere > 1).then_some(inn.antall_talere);
            let r = talere::finn_turer(lyd, &m.segmentering(), &m.stemme(), antall, inn.terskel, |p| {
                let _ = send2.send(Nytt::Talere(p));
            });
            let _ = send2.send(Nytt::Talere(1.0));
            r
        });
        let mut f = Fremdrift { tale: 0.0, talere: 0.0, tekst: String::new() };
        for n in motta {
            f.tekst.clear();
            match n {
                Nytt::Tale(p, t) => (f.tale, f.tekst) = (p, t),
                Nytt::Talere(p) => f.talere = p,
            }
            meld(f.clone());
        }
        let ord = tekst.join().map_err(|_| anyhow!("Talegjenkjenningen krasjet"))??;
        let turer = turer.join().map_err(|_| anyhow!("Talerskillingen krasjet"))??;
        Ok(talere::fordel(ord, &turer))
    })
}
