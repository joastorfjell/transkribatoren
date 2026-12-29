//! Kommandolinje for testing og automatisering:
//!   transkriber <fil> --modeller <mappe> [--modell x.bin] [--ordbok x.json] [--talere N]
//!               [--sprak no] [--format txt|md|srt|json] [--cpu] [--terskel 0.5] [--ut fil]

use anyhow::{bail, Context, Result};
use kjerne::{eksport, lyd, motor, ordbok::Ordbok, prosjekt::Prosjekt};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() -> Result<()> {
    let (mut fil, mut v) = (None, HashMap::new());
    let mut a = std::env::args().skip(1);
    while let Some(x) = a.next() {
        match x.strip_prefix("--") {
            Some(n @ ("cpu" | "bare-talere")) => drop(v.insert(n.to_string(), String::new())),
            Some(n) => drop(v.insert(n.to_string(), a.next().with_context(|| format!("--{n} mangler verdi"))?)),
            None => fil = Some(PathBuf::from(x)),
        }
    }
    let Some(fil) = fil else { bail!("Bruk: transkriber <fil> --modeller <mappe> [--ordbok x.json] ...") };
    let mappe = PathBuf::from(v.get("modeller").map_or("models", |s| s));
    let modell = match v.get("modell") {
        Some(m) => mappe.join(m),
        None => motor::sprakmodeller(&mappe).into_iter().next().context("Fant ingen språkmodell")?,
    };
    let ordbok = v.get("ordbok").map(|p| Ordbok::fra_json(&std::fs::read_to_string(p)?)).transpose()?;
    let inn = motor::Innstillinger {
        sprak: v.get("sprak").cloned().unwrap_or("no".into()),
        antall_talere: v.get("talere").map_or(Ok(0), |s| s.parse())?,
        bruk_gpu: !v.contains_key("cpu"),
        terskel: v.get("terskel").map_or(Ok(kjerne::talere::TERSKEL), |s| s.parse())?,
    };
    let t = Instant::now();
    let pcm = lyd::les_fil(&fil, |_| {})?;
    let varighet = pcm.len() as f32 / kjerne::RATE as f32;
    eprintln!("lest {varighet:.1} s lyd på {:.1?}; GPU: {:?}; modell: {}", t.elapsed(), kjerne::tale::gpu(), modell.display());
    if v.contains_key("bare-talere") {
        // Måling av talerskillingen alene: skriver turene som JSON.
        let m = motor::Modeller { mappe };
        let n = (inn.antall_talere > 1).then_some(inn.antall_talere);
        let t = Instant::now();
        let turer = kjerne::talere::finn_turer(&pcm, &m.segmentering(), &m.stemme(), n, inn.terskel, |_| {})?;
        eprintln!("talerskilling: {:.1?}", t.elapsed());
        let y: Vec<_> = turer.iter().map(|t| serde_json::json!({"start": t.start, "slutt": t.slutt, "taler": t.taler.to_string()})).collect();
        println!("{}", serde_json::json!({ "ytringer": y }));
        return Ok(());
    }
    let t = Instant::now();
    let mut ferdig = (None, None);
    let (ytringer, n) = motor::kjor(&pcm, &modell, &motor::Modeller { mappe }, ordbok.as_ref(), &inn, &AtomicBool::new(false), |f| {
        if f.tale >= 1.0 { ferdig.0.get_or_insert(t.elapsed()); }
        if f.talere >= 1.0 { ferdig.1.get_or_insert(t.elapsed()); }
    })?;
    eprintln!("ferdig på {:.1?} ({:.1}x sanntid), {n} talere. tale {:.1?}, talere {:.1?}", t.elapsed(), varighet / t.elapsed().as_secs_f32(), ferdig.0, ferdig.1);
    let p = Prosjekt {
        tittel: fil.file_stem().unwrap_or_default().to_string_lossy().into(),
        varighet,
        talere: (1..=n).map(|i| format!("Taler {i}")).collect(),
        ytringer,
        ..Default::default()
    };
    let ut = eksport::eksporter(&p, v.get("format").map_or("txt", |s| s), true)?;
    match v.get("ut") {
        Some(f) => std::fs::write(f, ut)?,
        None => print!("{ut}"),
    }
    Ok(())
}
