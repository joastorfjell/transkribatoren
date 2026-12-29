//! Eksport til tekstformater.

use crate::prosjekt::{Prosjekt, Ytring};
use anyhow::{bail, Result};
use std::fmt::Write;

pub fn eksporter(p: &Prosjekt, format: &str, tidskoder: bool) -> Result<String> {
    Ok(match format {
        "txt" => tekst(p, tidskoder),
        "md" => markdown(p, tidskoder),
        "srt" => srt(p),
        "json" => json(p)?,
        _ => bail!("Ukjent eksportformat: {format}"),
    })
}

fn navn(p: &Prosjekt, y: &Ytring) -> String {
    p.talere.get(y.taler).cloned().unwrap_or_else(|| format!("Taler {}", y.taler + 1))
}

pub fn klokke(s: f32) -> String {
    let s = s.max(0.0) as u32;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// Påfølgende ytringer fra samme (navngitte) taler slås sammen til ett avsnitt.
fn avsnitt(p: &Prosjekt) -> Vec<(String, f32, String)> {
    let mut ut: Vec<(String, f32, String)> = Vec::new();
    for y in p.ytringer.iter().filter(|y| !y.ord.is_empty()) {
        let n = navn(p, y);
        match ut.last_mut() {
            Some(s) if s.0 == n => {
                s.2.push(' ');
                s.2.push_str(&y.tekst());
            }
            _ => ut.push((n, y.start(), y.tekst())),
        }
    }
    ut
}

fn tekst(p: &Prosjekt, tid: bool) -> String {
    let mut ut = String::new();
    for (n, t, s) in avsnitt(p) {
        if tid {
            let _ = write!(ut, "[{}] ", klokke(t));
        }
        let _ = write!(ut, "{n}: {s}\n\n");
    }
    ut.trim_end().to_string() + "\n"
}

fn markdown(p: &Prosjekt, tid: bool) -> String {
    let mut ut = format!("# {}\n\n", p.tittel);
    for (n, t, s) in avsnitt(p) {
        let _ = write!(ut, "**{n}**");
        if tid {
            let _ = write!(ut, " ({})", klokke(t));
        }
        let _ = write!(ut, "\n\n{s}\n\n");
    }
    ut.trim_end().to_string() + "\n"
}

fn srt(p: &Prosjekt) -> String {
    let tid = |s: f32| {
        let ms = (s.max(0.0) * 1000.0).round() as u64;
        format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
    };
    let mut ut = String::new();
    let mut nr = 0;
    for y in &p.ytringer {
        // Undertekster deles i biter på maks 80 tegn, helst ved tegnsetting.
        let mut fra = 0;
        while fra < y.ord.len() {
            let (mut til, mut lengde) = (fra, 0);
            while til < y.ord.len() && (til == fra || lengde + y.ord[til].t.chars().count() < 80) {
                lengde += y.ord[til].t.chars().count() + 1;
                til += 1;
                if lengde > 40 && y.ord[til - 1].t.ends_with(['.', ',', '?', '!', ':']) {
                    break;
                }
            }
            let bit = &y.ord[fra..til];
            let tekst = bit.iter().map(|o| o.t.as_str()).collect::<Vec<_>>().join(" ");
            let start = bit[0].start;
            let slutt = bit[bit.len() - 1].slutt.max(start + 0.5);
            nr += 1;
            let hvem = if fra == 0 { navn(p, y) + ": " } else { String::new() };
            let _ = write!(ut, "{nr}\n{} --> {}\n{hvem}{tekst}\n\n", tid(start), tid(slutt));
            fra = til;
        }
    }
    ut
}

fn json(p: &Prosjekt) -> Result<String> {
    let ytringer: Vec<_> = p
        .ytringer
        .iter()
        .filter(|y| !y.ord.is_empty())
        .map(|y| serde_json::json!({"taler": navn(p, y), "start": y.start(), "slutt": y.slutt(), "tekst": y.tekst()}))
        .collect();
    let v = serde_json::json!({"tittel": p.tittel, "varighet": p.varighet, "ytringer": ytringer});
    Ok(serde_json::to_string_pretty(&v)?)
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::prosjekt::Ord;

    fn y(taler: usize, start: f32, tekst: &str) -> Ytring {
        let ord = tekst
            .split(' ')
            .enumerate()
            .map(|(i, t)| Ord { t: t.into(), start: start + i as f32, slutt: start + i as f32 + 0.9, p: 1.0, ..Default::default() })
            .collect();
        Ytring { taler, ord }
    }

    fn prosjekt() -> Prosjekt {
        Prosjekt {
            tittel: "Møte".into(),
            talere: vec!["Kari".into(), "Ola".into(), "Kari".into()],
            ytringer: vec![y(0, 0.0, "Hei alle."), y(2, 3.0, "Vi starter."), y(1, 3661.5, "Greit.")],
            ..Default::default()
        }
    }

    #[test]
    fn like_navn_slas_sammen() {
        assert_eq!(eksporter(&prosjekt(), "txt", false).unwrap(), "Kari: Hei alle. Vi starter.\n\nOla: Greit.\n");
        assert_eq!(
            eksporter(&prosjekt(), "txt", true).unwrap(),
            "[00:00:00] Kari: Hei alle. Vi starter.\n\n[01:01:01] Ola: Greit.\n"
        );
    }

    #[test]
    fn srt_tider_og_deling() {
        let s = eksporter(&prosjekt(), "srt", true).unwrap();
        assert!(s.contains("3\n01:01:01,500 --> 01:01:02,400\nOla: Greit.\n"), "{s}");
        let mut p = prosjekt();
        p.ytringer = vec![y(0, 0.0, &vec!["ordet"; 60].join(" "))];
        let s = eksporter(&p, "srt", true).unwrap();
        assert!(s.lines().all(|l| l.chars().count() <= 90));
        assert_eq!(s.matches("ordet").count(), 60);
    }

    #[test]
    fn ukjent_format_avvises() {
        assert!(eksporter(&prosjekt(), "exe", false).is_err());
    }
}
