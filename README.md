# Transkribatoren

Tar opp eller åpner lyd og video, skriver ned det som blir sagt, skiller talerne og lar deg rette før eksport.
Alt kjører lokalt. Programmet har ingen nettverkskode, og grensesnittet er sperret mot å kontakte nettsteder.
(Vinduet tegnes av WebView2 i Windows, som oppdateres av Microsoft uavhengig av programmet.)

## Bruk

1. **Ta opp** (mikrofon, PC-lyd eller begge) eller **Åpne fil** (wav, mp3, m4a, flac, ogg, opus, mp4, mov, mkv, webm).
   Andre formater, som wma og avi, virker hvis `ffmpeg` er installert.
2. Velg ordbok, språk og antall talere. Vet du antallet, oppgi det.
3. Navngi talerne til høyre. «Hør» spiller et eksempel. To talere med samme navn slås sammen.
4. Rett teksten. Understrekede ord er usikre, rettet av ordboken eller ligner på en term.
   «Erstatt alle» med «Husk i ordboken» gjør at samme feil rettes av seg selv neste gang.
5. **Eksporter** til `.txt`, `.md`, `.srt` eller `.json`, eller kopier teksten.

## Ordbøker

JSON-filer med navn og faguttrykk. Formatet og oppskriften til Claude står i [ordboker/LES-MEG.md](ordboker/LES-MEG.md);
knappen «Kopier oppskrift til Claude» i programmet gir samme tekst. Lim svaret rett inn i programmet.

Ordboken brukes to ganger: de viktigste termene gis til språkmodellen før hver lydbit, og kjente feilhøringer
(`feilhort`) rettes etterpå.

## Modeller

| | NB-Whisper Large | Whisper Turbo |
|---|---|---|
| Størrelse | 1,1 GB | 0,6 GB |
| Ordfeil, opplest norsk (FLEURS, 24 setninger) | 5,8 % | 9,2 % |
| Ordfeil, stortingsdebatt (6 min)¹ | 22,5 % | 22,8 % |
| Fart, RTX 4070 Laptop | 13–16× sanntid | 23–26× sanntid |
| Fart, i9-13900H uten GPU | ca. 1× | ca. 1,3× |
| Følger ordboken | delvis | godt |
| Engelsk | oversetter til norsk | ja |

¹ Referatet er redigert og skriver tall med bokstaver, så det reelle tallet er lavere for begge.

Talerskillingen traff riktig taler 87,5 % av tiden på stortingsdebatten og fant riktig antall hovedtalere (5).
Andre Whisper-modeller i ggml-format kan legges i `%LOCALAPPDATA%\no.transkribatoren.desktop\modeller`.

## Bygge

Krever Rust, Python, Node og Visual Studio Build Tools (C++). Resten hentes til `.tools\` første gang.

```powershell
.\skript\bygg.ps1          # begge modeller
.\skript\bygg.ps1 -Liten   # bare Whisper Turbo
```

Installereren havner i `installer\`. For vanlige cargo-kommandoer: kjør `. .\skript\miljo.ps1` først. Uten den
bygges whisper.cpp uoptimalisert og blir ubrukelig treg. Byggecachen ligger i `C:\tkb` fordi stiene ellers blir for lange.

```powershell
cargo test --release -p kjerne -p transkribatoren --features vulkan
cargo run --release -p kjerne --features vulkan --bin transkriber -- opptak.m4a --modeller models\pakke --ordbok ordboker\world-of-warcraft.json
```

**Mac og Linux** er ikke bygd eller testet ennå. Koden er skrevet for det: bruk `--features metal` på Mac
(`vulkan` på Linux) og sett `bundle.targets` til `dmg` eller `deb`/`appimage`.

## Oppbygning

- `kjerne/` – motoren: `lyd` (dekoding), `opptak`, `tale` (Whisper), `talere` (talerskilling), `ordbok`, `eksport`, `motor` (hele løpet)
- `src-tauri/` – skrivebordsprogrammet og lagring på disk
- `ui/` – grensesnittet, ren HTML/CSS/JS uten byggesteg

## Lisens

[MIT](LICENSE). Modellene og bibliotekene har egne lisenser, se [LISENSER.md](LISENSER.md).
