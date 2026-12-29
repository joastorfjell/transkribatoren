#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod lager;

use kjerne::motor::{self, Fremdrift, Innstillinger, Modeller};
use kjerne::{eksport, lyd, opptak, ordbok::Ordbok, prosjekt::Prosjekt, tale};
use lager::Lager;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

type Svar<T> = Result<T, String>;

fn feil(e: impl Into<anyhow::Error>) -> String {
    format!("{:#}", e.into())
}

struct App {
    lager: Lager,
    ressurser: PathBuf,
    opptak: Mutex<Option<(String, opptak::Opptak)>>,
    opptatt: AtomicBool,
    avbryt: AtomicBool,
}

impl App {
    fn modeller(&self) -> Vec<PathBuf> {
        let mut m = motor::sprakmodeller(&self.ressurser.join("modeller"));
        m.extend(motor::sprakmodeller(&self.lager.mappe.join("modeller")));
        m
    }

    fn stopp_opptak(&self) -> Svar<Option<Prosjekt>> {
        let Some((id, o)) = self.opptak.lock().unwrap().take() else { return Ok(None) };
        let varighet = o.stopp().map_err(feil)?;
        let mut p = self.lager.hent(&id).map_err(feil)?;
        p.varighet = varighet;
        self.lager.lagre(&p).map_err(feil)?;
        Ok(Some(p))
    }
}

/// Frigjør «opptatt»-flagget også når jobben feiler.
struct Vakt<'a>(&'a AtomicBool);
impl<'a> Vakt<'a> {
    fn ta(f: &'a AtomicBool) -> Svar<Self> {
        if f.swap(true, Ordering::SeqCst) {
            return Err("En annen jobb pågår allerede.".into());
        }
        Ok(Self(f))
    }
}
impl Drop for Vakt<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

#[derive(Serialize)]
struct Info {
    modeller: Vec<String>,
    gpu: Option<String>,
    mikrofoner: Vec<String>,
    datamappe: String,
    oppskrift: &'static str,
}

#[tauri::command(async)]
fn info(app: State<App>) -> Info {
    Info {
        modeller: app
            .modeller()
            .iter()
            .filter_map(|m| m.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect(),
        gpu: tale::gpu(),
        mikrofoner: opptak::mikrofoner(),
        datamappe: app.lager.mappe.display().to_string(),
        oppskrift: include_str!("../../ordboker/LES-MEG.md"),
    }
}

#[tauri::command(async)]
fn prosjekter(app: State<App>) -> Vec<lager::Sammendrag> {
    app.lager.liste()
}

#[tauri::command(async)]
fn hent(app: State<App>, id: String) -> Svar<Prosjekt> {
    app.lager.hent(&id).map_err(feil)
}

#[tauri::command(async)]
fn lydfil(app: State<App>, id: String) -> Svar<String> {
    Ok(app.lager.lyd(&id).map_err(feil)?.display().to_string())
}

#[tauri::command(async)]
fn lagre(app: State<App>, prosjekt: Prosjekt) -> Svar<()> {
    app.lager.lagre(&prosjekt).map_err(feil)
}

#[tauri::command(async)]
fn slett(app: State<App>, id: String) -> Svar<()> {
    app.lager.slett(&id).map_err(feil)
}

#[tauri::command(async)]
fn importer(h: AppHandle, app: State<App>, sti: PathBuf) -> Svar<Prosjekt> {
    let _vakt = Vakt::ta(&app.opptatt)?;
    let pcm = lyd::les_fil(&sti, |p| drop(h.emit("import", p))).map_err(feil)?;
    let tittel = sti.file_stem().map_or("Uten navn".into(), |s| s.to_string_lossy().into_owned());
    let mut p = app.lager.nytt(tittel).map_err(feil)?;
    p.varighet = pcm.len() as f32 / kjerne::RATE as f32;
    let skrevet = app.lager.lyd(&p.id).and_then(|f| lyd::skriv_wav(&f, &pcm)).and_then(|_| app.lager.lagre(&p));
    if let Err(e) = skrevet {
        let _ = app.lager.slett(&p.id);
        return Err(feil(e));
    }
    Ok(p)
}

#[tauri::command(async)]
fn start_opptak(app: State<App>, tittel: String, mikrofon: Option<String>, pc_lyd: bool) -> Svar<()> {
    let mut o = app.opptak.lock().unwrap();
    if o.is_some() {
        return Err("Et opptak pågår allerede.".into());
    }
    let p = app.lager.nytt(tittel).map_err(feil)?;
    match app.lager.lyd(&p.id).and_then(|f| opptak::Opptak::start(&f, mikrofon, pc_lyd)) {
        Ok(ny) => {
            *o = Some((p.id, ny));
            Ok(())
        }
        Err(e) => {
            let _ = app.lager.slett(&p.id);
            Err(feil(e))
        }
    }
}

#[derive(Serialize)]
struct Opptaksstatus {
    sekunder: f32,
    niva: f32,
    brutt: bool,
}

#[tauri::command(async)]
fn opptaksstatus(app: State<App>) -> Option<Opptaksstatus> {
    app.opptak.lock().unwrap().as_ref().map(|(_, o)| Opptaksstatus {
        sekunder: o.start.elapsed().as_secs_f32(),
        niva: o.niva(),
        brutt: o.brutt(),
    })
}

#[tauri::command(async)]
fn stopp_opptak(app: State<App>) -> Svar<Prosjekt> {
    app.stopp_opptak()?.ok_or_else(|| "Ingen opptak pågår.".into())
}

#[tauri::command(async)]
fn transkriber(
    h: AppHandle,
    app: State<App>,
    id: String,
    modell: String,
    ordbok: Option<String>,
    innstillinger: Innstillinger,
) -> Svar<Prosjekt> {
    let _vakt = Vakt::ta(&app.opptatt)?;
    app.avbryt.store(false, Ordering::SeqCst);
    let mut p = app.lager.hent(&id).map_err(feil)?;
    let bok: Option<Ordbok> = ordbok.as_deref().map(|n| app.lager.ordbok(n)).transpose().map_err(feil)?;
    let sti = app
        .modeller()
        .into_iter()
        .find(|m| m.file_stem().is_some_and(|s| s.to_string_lossy() == modell))
        .ok_or("Fant ikke språkmodellen.")?;
    let pcm = app.lager.lyd(&id).and_then(|f| lyd::les_wav(&f)).map_err(feil)?;
    let m = Modeller { mappe: app.ressurser.join("modeller") };
    let (ytringer, n) = motor::kjor(&pcm, &sti, &m, bok.as_ref(), &innstillinger, &app.avbryt, |f: Fremdrift| {
        let _ = h.emit("fremdrift", f);
    })
    .map_err(feil)?;
    p.ytringer = ytringer;
    p.talere = (1..=n.max(1)).map(|i| format!("Taler {i}")).collect();
    p.ordbok = ordbok;
    p.modell = Some(modell);
    app.lager.lagre(&p).map_err(feil)?;
    Ok(p)
}

#[tauri::command(async)]
fn avbryt(app: State<App>) {
    app.avbryt.store(true, Ordering::SeqCst);
}

#[tauri::command(async)]
fn ordboker(app: State<App>) -> Vec<Ordbok> {
    app.lager.ordboker()
}

#[tauri::command(async)]
fn lagre_ordbok(app: State<App>, json: String, erstatter: Option<String>) -> Svar<Ordbok> {
    app.lager.lagre_ordbok(&json, erstatter.as_deref()).map_err(feil)
}

#[tauri::command(async)]
fn les_ordbokfil(sti: PathBuf) -> Svar<String> {
    let t = std::fs::read_to_string(sti).map_err(feil)?;
    Ordbok::fra_json(&t).map_err(feil)?;
    Ok(t)
}

#[tauri::command(async)]
fn slett_ordbok(app: State<App>, navn: String) -> Svar<()> {
    app.lager.slett_ordbok(&navn).map_err(feil)
}

/// Med `sti` skrives filen; uten returneres teksten (til utklippstavlen).
#[tauri::command(async)]
fn eksporter(app: State<App>, id: String, format: String, tidskoder: bool, sti: Option<PathBuf>) -> Svar<String> {
    let p = app.lager.hent(&id).map_err(feil)?;
    let t = eksport::eksporter(&p, &format, tidskoder).map_err(feil)?;
    if let Some(s) = sti {
        std::fs::write(s, &t).map_err(feil)?;
    }
    Ok(t)
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|h| {
            let mappe = match std::env::var_os("TRANSKRIBATOREN_DATA") {
                Some(m) => m.into(),
                None => h.path().app_local_data_dir()?,
            };
            let ressurser = h.path().resource_dir()?;
            let lager = Lager::apne(mappe, &ressurser.join("ordboker"))?;
            h.asset_protocol_scope().allow_directory(lager.mappe.join("prosjekter"), true)?;
            h.manage(App {
                lager,
                ressurser,
                opptak: Mutex::new(None),
                opptatt: AtomicBool::new(false),
                avbryt: AtomicBool::new(false),
            });
            Ok(())
        })
        .on_window_event(|v, e| {
            if let tauri::WindowEvent::CloseRequested { .. } = e {
                let _ = v.state::<App>().stopp_opptak();
            }
        })
        .invoke_handler(tauri::generate_handler![
            info, prosjekter, hent, lydfil, lagre, slett, importer, start_opptak, opptaksstatus, stopp_opptak,
            transkriber, avbryt, ordboker, lagre_ordbok, les_ordbokfil, slett_ordbok, eksporter
        ])
        .run(tauri::generate_context!())
        .expect("programmet kunne ikke starte");
}
