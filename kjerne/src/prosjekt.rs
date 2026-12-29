//! Datamodellen som redigeres i GUI-et og lagres som JSON.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Ord {
    /// Ordet med tilhørende tegnsetting, uten mellomrom.
    pub t: String,
    pub start: f32,
    pub slutt: f32,
    /// Modellens sikkerhet, 0..1.
    pub p: f32,
    /// Det modellen skrev, dersom ordboken rettet ordet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
    /// Ordbokterm som ligner, men som ikke er lik nok til å rettes automatisk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forslag: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ytring {
    /// Indeks i `Prosjekt::talere`.
    pub taler: usize,
    pub ord: Vec<Ord>,
}

impl Ytring {
    pub fn tekst(&self) -> String {
        self.ord.iter().map(|o| o.t.as_str()).collect::<Vec<_>>().join(" ")
    }
    pub fn start(&self) -> f32 {
        self.ord.first().map_or(0.0, |o| o.start)
    }
    pub fn slutt(&self) -> f32 {
        self.ord.last().map_or(0.0, |o| o.slutt)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Prosjekt {
    pub id: String,
    pub tittel: String,
    /// Unix-tid i millisekunder.
    pub opprettet: u64,
    /// Lengde i sekunder.
    pub varighet: f32,
    #[serde(default)]
    pub talere: Vec<String>,
    #[serde(default)]
    pub ytringer: Vec<Ytring>,
    #[serde(default)]
    pub ordbok: Option<String>,
    #[serde(default)]
    pub modell: Option<String>,
}
