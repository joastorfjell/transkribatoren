//! Transkribatorens motor: lyd inn, tekst med talere ut. Ingen nettverkskode finnes her.

pub mod eksport;
pub mod lyd;
pub mod motor;
pub mod opptak;
pub mod ordbok;
pub mod prosjekt;
pub mod tale;
pub mod talere;

/// All intern lyd er mono i denne raten; det er det modellene forventer.
pub const RATE: u32 = 16_000;
