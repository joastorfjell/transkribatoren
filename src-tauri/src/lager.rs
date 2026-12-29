//! Lagring på disk: `prosjekter/<id>/{prosjekt.json, lyd.wav}` og `ordboker/*.json`.

use anyhow::{bail, Context, Result};
use kjerne::{ordbok::Ordbok, prosjekt::Prosjekt};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Lager {
    pub mappe: PathBuf,
}

#[derive(Serialize)]
pub struct Sammendrag {
    id: String,
    tittel: String,
    opprettet: u64,
    varighet: f32,
    talere: Vec<String>,
    ferdig: bool,
}

impl Lager {
    pub fn apne(mappe: PathBuf, medfolgende: &Path) -> Result<Self> {
        fs::create_dir_all(mappe.join("prosjekter"))?;
        fs::create_dir_all(mappe.join("modeller"))?;
        let boker = mappe.join("ordboker");
        if !boker.exists() {
            fs::create_dir_all(&boker)?;
            for f in fs::read_dir(medfolgende).into_iter().flatten().flatten() {
                let n = f.file_name().to_string_lossy().into_owned();
                if n.ends_with(".json") && n != "ordbok.schema.json" {
                    fs::copy(f.path(), boker.join(n))?;
                }
            }
        }
        Ok(Self { mappe })
    }

    /// Id-er kommer fra grensesnittet og blir til mappenavn, så bare sifre slipper gjennom.
    fn prosjektmappe(&self, id: &str) -> Result<PathBuf> {
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
            bail!("Ugyldig prosjekt-id");
        }
        Ok(self.mappe.join("prosjekter").join(id))
    }

    pub fn lyd(&self, id: &str) -> Result<PathBuf> {
        Ok(self.prosjektmappe(id)?.join("lyd.wav"))
    }

    pub fn nytt(&self, tittel: String) -> Result<Prosjekt> {
        let ms = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as u64;
        let p = Prosjekt { id: ms.to_string(), tittel, opprettet: ms, ..Default::default() };
        fs::create_dir(self.prosjektmappe(&p.id)?)?;
        self.lagre(&p)?;
        Ok(p)
    }

    pub fn hent(&self, id: &str) -> Result<Prosjekt> {
        let t = fs::read_to_string(self.prosjektmappe(id)?.join("prosjekt.json")).context("Fant ikke prosjektet")?;
        let mut p: Prosjekt = serde_json::from_str(&t).context("Prosjektfilen er skadet")?;
        if p.varighet == 0.0 {
            // Opptaket ble avbrutt (krasj, strømbrudd): lengden finnes i lydfilen.
            if let Ok(r) = hound_varighet(&self.lyd(id)?) {
                p.varighet = r;
            }
        }
        Ok(p)
    }

    pub fn lagre(&self, p: &Prosjekt) -> Result<()> {
        skriv_trygt(&self.prosjektmappe(&p.id)?.join("prosjekt.json"), &serde_json::to_string(p)?)
    }

    pub fn slett(&self, id: &str) -> Result<()> {
        fs::remove_dir_all(self.prosjektmappe(id)?).context("Kunne ikke slette prosjektet")
    }

    pub fn liste(&self) -> Vec<Sammendrag> {
        let mut ut: Vec<Sammendrag> = fs::read_dir(self.mappe.join("prosjekter"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|f| self.hent(&f.file_name().to_string_lossy()).ok())
            .map(|p| Sammendrag {
                ferdig: p.modell.is_some(),
                id: p.id,
                tittel: p.tittel,
                opprettet: p.opprettet,
                varighet: p.varighet,
                talere: p.talere,
            })
            .collect();
        ut.sort_by_key(|p| std::cmp::Reverse(p.opprettet));
        ut
    }

    fn ordbokfiler(&self) -> Vec<(PathBuf, Ordbok)> {
        let mut ut: Vec<(PathBuf, Ordbok)> = fs::read_dir(self.mappe.join("ordboker"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|e| e == "json"))
            .filter_map(|f| Some((f.path(), Ordbok::fra_json(&fs::read_to_string(f.path()).ok()?).ok()?)))
            .collect();
        ut.sort_by_key(|(_, o)| o.navn.to_lowercase());
        ut
    }

    pub fn ordboker(&self) -> Vec<Ordbok> {
        self.ordbokfiler().into_iter().map(|x| x.1).collect()
    }

    pub fn ordbok(&self, navn: &str) -> Result<Ordbok> {
        let treff = self.ordbokfiler().into_iter().find(|(_, o)| o.navn == navn);
        treff.map(|x| x.1).with_context(|| format!("Fant ikke ordboken «{navn}»"))
    }

    /// Lagrer en ordbok. `erstatter` er navnet den hadde før redigering, om noe.
    pub fn lagre_ordbok(&self, json: &str, erstatter: Option<&str>) -> Result<Ordbok> {
        let o = Ordbok::fra_json(json)?;
        let filer = self.ordbokfiler();
        let finn = |n: &str| filer.iter().find(|(_, x)| x.navn == n).map(|x| x.0.clone());
        if erstatter != Some(o.navn.as_str()) && finn(&o.navn).is_some() {
            bail!("Det finnes allerede en ordbok som heter «{}».", o.navn);
        }
        let sti = erstatter.and_then(finn).unwrap_or_else(|| self.ledig_ordbokfil(&o.navn));
        skriv_trygt(&sti, &serde_json::to_string_pretty(&o)?)?;
        Ok(o)
    }

    fn ledig_ordbokfil(&self, navn: &str) -> PathBuf {
        let rent: String = navn.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).take(60).collect();
        let sti = |s: String| self.mappe.join("ordboker").join(s + ".json");
        let forste = sti(rent.clone());
        if !forste.exists() {
            return forste;
        }
        (2..).map(|i| sti(format!("{rent}-{i}"))).find(|p| !p.exists()).unwrap()
    }

    pub fn slett_ordbok(&self, navn: &str) -> Result<()> {
        if let Some((f, _)) = self.ordbokfiler().into_iter().find(|(_, o)| o.navn == navn) {
            fs::remove_file(f)?;
        }
        Ok(())
    }
}

fn hound_varighet(f: &Path) -> Result<f32> {
    let bytes = fs::metadata(f)?.len().saturating_sub(44);
    Ok(bytes as f32 / 2.0 / kjerne::RATE as f32)
}

/// Skriver til en midlertidig fil først, så et krasj aldri etterlater en halv fil.
fn skriv_trygt(sti: &Path, innhold: &str) -> Result<()> {
    let tmp = sti.with_extension("tmp");
    fs::write(&tmp, innhold)?;
    fs::rename(&tmp, sti)?;
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;

    fn lager(navn: &str) -> Lager {
        let m = std::env::temp_dir().join(format!("transkr-lager-{navn}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&m);
        Lager::apne(m, &Path::new(env!("CARGO_MANIFEST_DIR")).join("../ordboker")).unwrap()
    }

    #[test]
    fn prosjekt_rundtur_og_ugyldig_id() {
        let l = lager("p");
        let mut p = l.nytt("Møte".into()).unwrap();
        p.varighet = 3.0;
        l.lagre(&p).unwrap();
        assert_eq!(l.hent(&p.id).unwrap(), p);
        assert_eq!(l.liste().len(), 1);
        for id in ["", "..", "../x", "1/2", "a"] {
            assert!(l.slett(id).is_err(), "{id}");
        }
        l.slett(&p.id).unwrap();
        assert!(l.liste().is_empty());
        fs::remove_dir_all(l.mappe).unwrap();
    }

    #[test]
    fn ordboker_lagres_uten_a_overskrive_hverandre() {
        let l = lager("o");
        let n = l.ordboker().len();
        assert!(n >= 2, "medfølgende ordbøker kopieres inn");
        l.lagre_ordbok(r#"{"navn":"A/B","termer":["x"]}"#, None).unwrap();
        l.lagre_ordbok(r#"{"navn":"A-B","termer":["y"]}"#, None).unwrap();
        assert_eq!(l.ordbok("A/B").unwrap().termer[0].term, "x");
        assert!(l.lagre_ordbok(r#"{"navn":"A-B"}"#, None).is_err());
        l.lagre_ordbok(r#"{"navn":"C","termer":[]}"#, Some("A-B")).unwrap();
        assert!(l.ordbok("A-B").is_err());
        l.slett_ordbok("C").unwrap();
        assert_eq!(l.ordboker().len(), n + 1);
        fs::remove_dir_all(l.mappe).unwrap();
    }
}
