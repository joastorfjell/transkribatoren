//! Ordbøker: spesialterminologi som mates til modellen før transkribering og brukes til
//! å rette opplagte feilhøringer etterpå. Formatet er beskrevet i `ordboker/LES-MEG.md`.

use crate::prosjekt::Ord;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ordbok {
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub skjema: Option<String>,
    pub navn: String,
    /// Én setning om hva opptaket handler om. Gis til modellen som kontekst.
    #[serde(default)]
    pub beskrivelse: String,
    /// Navn som foreslås når talerne skal navngis.
    #[serde(default)]
    pub talere: Vec<String>,
    /// Viktigste termer først: modellen har plass til omtrent 50–80.
    #[serde(default)]
    pub termer: Vec<Term>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "RaaTerm")]
pub struct Term {
    pub term: String,
    /// Skrivemåter modellen typisk ender på. Disse rettes automatisk til `term`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub feilhort: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub forklaring: String,
}

/// En term kan skrives som ren tekst eller som objekt.
#[derive(Deserialize)]
#[serde(untagged)]
enum RaaTerm {
    Tekst(String),
    Objekt {
        term: String,
        #[serde(default, alias = "feilhørt")]
        feilhort: Vec<String>,
        #[serde(default)]
        forklaring: String,
    },
}

impl From<RaaTerm> for Term {
    fn from(r: RaaTerm) -> Self {
        match r {
            RaaTerm::Tekst(term) => Term { term, feilhort: vec![], forklaring: String::new() },
            RaaTerm::Objekt { term, feilhort, forklaring } => Term { term, feilhort, forklaring },
        }
    }
}

impl Ordbok {
    pub fn fra_json(tekst: &str) -> Result<Self> {
        let mut o: Ordbok = serde_json::from_str(tekst.trim_start_matches('\u{feff}'))
            .context("Filen er ikke en gyldig ordbok")?;
        o.navn = o.navn.trim().to_string();
        if o.navn.is_empty() {
            bail!("Ordboken mangler «navn».");
        }
        for t in &mut o.termer {
            t.term = t.term.trim().to_string();
        }
        o.termer.retain(|t| !t.term.is_empty());
        Ok(o)
    }

    /// Teksten modellen får som forhåndskontekst. `teller` gir antall tokens for en tekst.
    /// Returnerer også hvor mange termer det ble plass til.
    pub fn ledetekst(&self, maks: usize, teller: impl Fn(&str) -> usize) -> (String, usize) {
        let mut tekst = self.beskrivelse.trim().to_string();
        if teller(&tekst) > maks / 2 {
            tekst.clear(); // en for lang beskrivelse skal ikke fortrenge termene
        }
        if !tekst.is_empty() {
            if !tekst.ends_with(['.', '!', '?']) {
                tekst.push('.');
            }
            tekst.push(' ');
        }
        let mut med = 0;
        let navn = self.talere.iter().map(|s| s.as_str());
        for (i, t) in self.termer.iter().map(|t| t.term.as_str()).chain(navn).enumerate() {
            let neste = format!("{tekst}{}{t}", if i == 0 { "" } else { ", " });
            if teller(&neste) + 1 > maks {
                break;
            }
            tekst = neste;
            med += 1;
        }
        if med > 0 {
            tekst.push('.');
        }
        (tekst.trim().to_string(), med.min(self.termer.len()))
    }

    /// Retter kjente feilhøringer og markerer ord som ligner på en term.
    pub fn rett(&self, ord: Vec<Ord>) -> Vec<Ord> {
        // Lengste fraser først, så «world of warcraft» vinner over «world».
        let mut regler: Vec<(Vec<String>, &str)> = Vec::new();
        for t in &self.termer {
            for f in &t.feilhort {
                let n: Vec<String> = f.split_whitespace().map(kjerne).filter(|s| !s.is_empty()).collect();
                if !n.is_empty() {
                    regler.push((n, &t.term));
                }
            }
            // Termens egen skrivemåte, for å rette store og små bokstaver («wig» → «WIG»).
            if t.term.chars().any(|c| c.is_uppercase()) {
                regler.push((t.term.split_whitespace().map(kjerne).collect(), &t.term));
            }
        }
        regler.sort_by_key(|(n, _)| std::cmp::Reverse(n.len()));

        let normer: Vec<String> = ord.iter().map(|o| kjerne(&o.t)).collect();
        let mut ut = Vec::with_capacity(ord.len());
        let mut i = 0;
        while i < ord.len() {
            let treff = regler.iter().find(|(n, _)| normer[i..].starts_with(n));
            if let Some((n, term)) = treff {
                let bit = &ord[i..i + n.len()];
                let foer: String = bit[0].t.chars().take_while(|c| !c.is_alphanumeric()).collect();
                let hale: String = {
                    let s: Vec<char> = bit[n.len() - 1].t.chars().rev().take_while(|c| !c.is_alphanumeric()).collect();
                    s.into_iter().rev().collect()
                };
                let original = bit.iter().map(|o| o.t.as_str()).collect::<Vec<_>>().join(" ");
                let ny = format!("{foer}{term}{hale}");
                ut.push(Ord {
                    original: (original != ny).then_some(original),
                    t: ny,
                    start: bit[0].start,
                    slutt: bit[n.len() - 1].slutt,
                    p: bit.iter().map(|o| o.p).fold(1.0, f32::min),
                    forslag: None,
                });
                i += n.len();
            } else {
                let mut o = ord[i].clone();
                o.forslag = self.forslag(&normer[i]);
                ut.push(o);
                i += 1;
            }
        }
        ut
    }

    fn forslag(&self, ord: &str) -> Option<String> {
        let n = ord.chars().count();
        if n < 5 {
            return None; // korte ord gir for mange falske treff
        }
        let mut best: Option<(usize, &str)> = None;
        for t in self.termer.iter().filter(|t| !t.term.contains(char::is_whitespace)) {
            let k = kjerne(&t.term);
            let m = k.chars().count();
            // Bøyninger («Testulittens») er ikke feilhøringer.
            if m < 5 || ord.starts_with(&k) || k == ord {
                if k == ord || (m >= 5 && ord.starts_with(&k)) {
                    return None;
                }
                continue;
            }
            let d = avstand(ord, &k);
            if d * 4 <= m.max(n) && best.map_or(true, |b| d < b.0) {
                best = Some((d, &t.term));
            }
        }
        best.map(|b| b.1.to_string())
    }
}

/// Ordet uten omkringliggende tegn, i små bokstaver.
fn kjerne(s: &str) -> String {
    s.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

/// Levenshtein-avstand.
fn avstand(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut rad: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diag = rad[0];
        rad[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let ny = (diag + (ca != *cb) as usize).min(rad[j] + 1).min(rad[j + 1] + 1);
            diag = rad[j + 1];
            rad[j + 1] = ny;
        }
    }
    rad[b.len()]
}

#[cfg(test)]
mod test {
    use super::*;

    fn bok() -> Ordbok {
        Ordbok::fra_json(
            r#"{"navn":"Test","beskrivelse":"Statusmøte i Firma","talere":["Sverre"],
               "termer":["Testulitten",{"term":"WIG","feilhørt":["vigg","vi g"]},{"term":"Onyxia","feilhort":["onik sia"]}]}"#,
        )
        .unwrap()
    }

    fn ord(s: &str) -> Vec<Ord> {
        s.split(' ')
            .enumerate()
            .map(|(i, t)| Ord { t: t.into(), start: i as f32, slutt: i as f32 + 1.0, p: 0.9, ..Default::default() })
            .collect()
    }

    fn tekst(o: &[Ord]) -> String {
        o.iter().map(|o| o.t.as_str()).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn retter_feilhoringer_med_tegnsetting_og_tid() {
        let r = bok().rett(ord("Vi tar «vi g», og onik sia. Så wig!"));
        assert_eq!(tekst(&r), "Vi tar «WIG», og Onyxia. Så WIG!");
        assert_eq!((r[2].start, r[2].slutt), (2.0, 4.0));
        assert_eq!(r[2].original.as_deref(), Some("«vi g»,"));
        assert_eq!(r[0].original, None);
    }

    #[test]
    fn foreslar_lignende_men_ikke_boyninger() {
        let r = bok().rett(ord("Testulatten Testulittens testulere vigge Testulitten"));
        let f: Vec<_> = r.iter().map(|o| o.forslag.as_deref()).collect();
        assert_eq!(f, [Some("Testulitten"), None, None, None, None]);
    }

    #[test]
    fn ledetekst_holder_seg_innenfor_grensen() {
        let teller = |s: &str| s.split_whitespace().count();
        assert_eq!(bok().ledetekst(50, teller), ("Statusmøte i Firma. Testulitten, WIG, Onyxia, Sverre.".into(), 3));
        let (t, n) = bok().ledetekst(6, teller);
        assert_eq!((t.as_str(), n), ("Statusmøte i Firma. Testulitten, WIG.", 2));
    }

    #[test]
    fn avviser_ugyldig() {
        assert!(Ordbok::fra_json("{}").is_err());
        assert!(Ordbok::fra_json(r#"{"navn":" "}"#).is_err());
        assert!(Ordbok::fra_json("\u{feff}{\"navn\":\"ok\"}").is_ok());
    }

    #[test]
    fn medfolgende_ordboker_er_gyldige() {
        let mappe = concat!(env!("CARGO_MANIFEST_DIR"), "/../ordboker");
        let mut antall = 0;
        for f in std::fs::read_dir(mappe).unwrap().flatten() {
            let navn = f.file_name().to_string_lossy().to_string();
            if navn.ends_with(".json") && navn != "ordbok.schema.json" {
                Ordbok::fra_json(&std::fs::read_to_string(f.path()).unwrap()).expect(&navn);
                antall += 1;
            }
        }
        assert!(antall >= 2);
    }
}
