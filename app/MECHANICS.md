# Mechanics — how the original works, and how this rebuild follows it

Everything in this file comes from static reading of the DYMO Connect install
(nothing was executed). Source of truth for the numbers:
`DYMO.LabelAPI.dll` (one of the .NET DLLs inside the DYMO Connect single-file
bundle), which carries its label definitions as **plain XML embedded in the
file's bytes**.

## Where the numbers came from

| What | File offset (in DYMO.LabelAPI.dll) | Evidence |
|---|---|---|
| `<Labels>` root (88 die-cut label defs) | 1,490,543 → 1,548,089 (`</Labels>` end) | byte-search + carve in `checks/c.ps1` |
| `<Papers>` root (paper size table) | 1,603,004 → 1,655,774 (`</Papers>` end) | byte-search + carve |
| `<VirtualPapers>` end | 1,973,375 | byte-search |

Carved copies live in `checks/unpacked/Labels.xml` and
`checks/unpacked/Papers.xml`; `app/mechanics.json` is generated from them by
`checks/genjson2.ps1`.

## Measurement unit: twips (this was the hard part)

The XML measures everything in **twips = 1/1440 inch** (1/20 of a printer
point). Proof, from the data itself:

- `30252 Address` stock: 1581 × 5040 units. 5040 ÷ 1440 = **exactly 3.5 in**,
  and DYMO sells 30252 as 1-1/8 × 3-1/2 in. 1581 ÷ 1440 = 1.098 in ≈ 1-1/8 in. ✓
- `30327 File Folder`: 806.4 × 4948.8; 4948.8 ÷ 1440 = 3.4375 in = 3-7/16 in
  exactly (its published size). ✓
- The `Rx/Ry = 90.708661417` corner radius = 1.6 mm, the real corner of an
  address label. (Earlier readings — metric point, then 1/72-inch point — were
  wrong and are corrected here; the address label would have been 1.7 m tall.)

### Toolchain note for the decompile pass

- **ILSpy CLI is unavailable** here: `dotnet` exists but has **no SDKs**, and
  `dotnet tool install --global ilspycmd` fails ("No .NET SDKs were found";
  the engine store marks ilspy "not installable"). All decompilation therefore
  goes through the built-in IL reader of this toolkit
  (`managed_members_list`, `include_il=true`, paged by type), plus a byte
  carver for the string pool (`#US`) of the DLL. Evidence ids are cited per
  function below.

## Decompiled label engine (read this session, with names and addresses)

### Unit conversion — proven from the code itself

- Chain: `DYMO.LabelAPI.DYMOPointConverters::TwipsToInches` (method token
  `0x06000669`, rva 95447) and `DYMOSizeConverters::TwipsToInches`
  (`0x060006b0`, rva 97743) both call
  `DYMO.CrossPlatform.Common.Helpers.ExtensionMethods::TwipsToInches`
  (double overload token `0x060002e9`, rva 38421; float overload `0x060002ea`,
  rva 38434) in `DYMO.CrossPlatform.Common.dll`.
- The float overload's IL bytes, read straight from the file, are
  `ldc.r4` **1440** followed by `div` — i.e. **`inches = twips / 1440.0`**.
  Not inferred from the XML anymore; it is the literal machine constant
  (evidence `ev_5d5199f9` and `ev_f01438fc`, finding fnd_6).

### Papers XML loader — the paper table really is parsed from XML at runtime

- Class `DYMO.LabelAPI.PaperInfoFactory` (type token `0x02000066`) owns the
  paper table: static constant `PAPERS_PATH` (field `0x04000458`), index
  dictionary `_papers` (field `0x0400045a`), `LoadPapers()` (method token
  `0x06000868`, rva 116355), `LoadPapers(string)` (`0x06000869`), and a family
  of parse helpers named exactly like the XML elements:
  `DieCutPaperInfoFromXElement`, `ContinuousPaperInfoFromXElement`,
  `IPaperInfoFromXElement`, `GetSizeFromElement`, `GetPointFromElement`
  (evidence `ev_3abfb2b6`, finding fnd_7).
- The parsed objects carry the fields the XML uses: `DieCutPaperInfo` holds
  margins, width, **length** and an **offset point**; `ContinuousPaperInfo`
  holds **tape width** and margins (class tokens `0x02000062`/`0x02000061`,
  evidence `ev_788000da`).
- Rule: one paper entry in `<Papers>` becomes one `IPaperInfo` in a
  name-keyed dictionary; custom papers are merged last via `AddCustomPapers`
  (`0x06000862`) and `AddNoDuplicate` (`0x06000863`), which *replace* an
  existing entry with the same name — the original's mechanism for user
  custom sizes.

### Label-XML fields the engine actually reads

Every one of these appears as a literal element name inside the embedded
`<Labels>` blob (decompiled from `DYMO.LabelAPI.dll` itself, evidence
`ev_fab7b30a`, finding fnd_8):

- `<DieCutLabel>`: `Name`, `Height`, `Width`, `PrinterName` (the driver name
  that maps a stock to a printer family), `IsCopyCut`, `Orientation` /
  `Rotate180`, `DrawCommands`, `Offset` (its own mm attribute), `PaperSize`
  with `Length` / `Width` / `Alignment`.
- `DrawCommands` children: `RoundedRect` with `Stroke` /
  `CornerStdRadius` (the 1.6 mm corner from the twips section),
  `FilledRectangle`, `Line`, `Text`, `Barcode`.
- `<ContinuousLabel>`: `Name`, `Length`, `TapeWidth`, `ShowMarksAlongSide`
  (tape stock is width + free length; the original marks the cut edge).
- Worked example (the stock used throughout this rebuild): 30252 Address —
  `Width` 89 mm, `Height` 35 mm; printable origin x = 6.75 mm from
  `PaperSize/Offset`. This is the same value pair the rebuild ships.
- Every one of these element names also appears as a literal string inside
  the code (`DieCutLabel` 180×, `DrawCommands` 398×, `TapeWidth` 35×,
  `RoundedRect` 6× …), proving the engine reads the same XML tags
  (finding fnd_8).
- `ContinuousPaperInfo::get_IsSpecial` (`0x060003dd`, rva 64297) hard-codes
  the strings "9mm D1" and "12mm D1"; a sister class hard-codes "6mm D1" and
  "12mm D1" (finding fnd_9). The loader, not the XML, decides which tape
  stocks are "special", and tape **widths** come from parsing the paper
  **name** text (e.g. "6mm") — the rebuild's tape parser does the same.

**Conversion used everywhere in the app: `mm = twips ÷ 1440 × 25.4`**
(the 1440 divisor and the mm multiplier are now both code-proven:
1440 from `TwipsToInches`' IL, 25.4 from the XML's own `mm` attributes).

## Label sizes (what the app ships)

- **76 die-cut presets** extracted from the 88 XML entries (12 were commented
  out or had only zero-size draw commands). Largest: 5918.4 twips = 104.4 mm.
  Each preset carries `id`, `paper_name`, `width/height` in twips and mm, and
  its outline shape (RoundedRect or a Path of Line/Arc segments).
- **83 continuous (tape) widths** parsed from the `<ContinuousLabel>` entries
  (6/9/12/19/24 mm Dymo tape). These are widths only — the length is free.
  The XML has **no** `<TapeLabel>` entries; tape geometry is in the app code,
  not this file (0 matches in the file-bounded byte search).
- **Printable area** for the person's printer: the `Papers` table's
  `LabelWriter400` paper group — the printer group that explicitly lists the
  DYMO LabelWriter 450 / 450 Turbo / 450 Twin Turbo / 450 DUO drivers. Each
  Paper there has `Size`, `PrintableSize`, `PrintableOrigin` and `Offset`
  (e.g. 30327: size 806.4×4948.8, printable 691.2×4545.6, origin 57.6,316.8,
  all twips).
- **Custom sizes**: any width/height the user types (mm), per the person's
  request — the original restricts editing to its stock list; the rebuild does
  not.

## What the app inherits vs. invents

- **Inherits (from the XML):** the standard label sizes and their shapes, the
  printable areas for the 450 family, the mm↔twip conversion.
- **Invents (this rebuild):** the whole UI (an Illustrator-style freeform
  canvas instead of the original's wizard-like UI), object model (text boxes,
  simple shapes placed freely), zoom/undo/save/load, PNG export, and the print
  path (Windows print dialog).
- **Neutral placeholders only:** no Dymo logos, branding, or artwork are
  copied. Preset names use the DYMO stock numbers (30252 etc.) because those
  are the factual names of the label sizes.

## Estimated / unknown (flagged honestly)

- The exact print pipeline of the original (how it rasterises and talks to the
  driver) was **not** analysed in this pass — the rebuild prints through the
  normal Windows print path instead. That's a difference, not a guess dressed
  as a fact.
- The 5918.4-twip (104.39 mm) presets carry a `.4` fraction; treated as-is.
- Tape widths parsed from paper-name text (e.g. "6mm"); they are the standard
  Dymo tape widths but the XML doesn't carry printable margins for them — the
  app uses a small fixed margin (flagged as a guess in code).
