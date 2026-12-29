# Lage ordbok til Transkribatoren

En ordbok er en JSON-fil. Be Claude om én slik (knappen «Kopier oppskrift til Claude» i programmet
kopierer denne teksten):

> Lag en ordbok til Transkribatoren for **[tema, f.eks. World of Warcraft-raid på norsk]**.
> Svar med bare JSON i formatet under.

```json
{
  "navn": "Kort navn",
  "beskrivelse": "Én setning om hva opptaket handler om, som i et referat.",
  "talere": ["Navn på mulige deltakere"],
  "termer": [
    "Enkel term",
    { "term": "Riktig skrivemåte", "feilhort": ["slik den ofte feiltolkes"], "forklaring": "valgfri" }
  ]
}
```

Regler:

1. **Viktigste først.** Språkmodellen har plass til omtrent 50–80 termer. Resten brukes bare til retting etterpå.
2. **Ta med egennavn, forkortelser, fagord og engelske låneord** som en vanlig nordmann ikke ville skrevet riktig.
   Utelat ord som står i en vanlig norsk ordbok.
3. **`feilhort` rettes blindt, overalt.** Før bare opp skrivemåter som ikke er vanlige ord eller fraser.
   Tenk lydlikt på norsk: «Onyxia» → «onik sia», «onixia». Er du usikker, la være.
4. `beskrivelse` skal være på samme språk som opptaket, høyst 250 tegn.
5. Skriv termene slik de skal stå i teksten, med riktig stor og liten bokstav.

Full spesifikasjon: `ordbok.schema.json`.
