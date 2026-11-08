# comically

<div align="center">
    <i>comically fast manga & comic optimizer for e-readers</i>
</div>

<br>

![preview](https://github.com/nicoburniske/comically/blob/main/assets/preview.png?raw=true)

<div align="center">

[![Crates.io](https://img.shields.io/crates/v/comically?style=flat-square)](https://crates.io/crates/comically)
[![License](https://img.shields.io/crates/l/comically?style=flat-square)](https://github.com/nicoburniske/comically/blob/main/LICENSE)

</div>

## what's this?

tired of manga looking terrible on your kindle? waiting forever for conversions?

comically is a blazing fast manga & comic optimizer built specifically for e-ink displays. preview pages right in your terminal, tweak the settings, then convert entire series in minutes, not hours.

**features:**
- live image previews in your terminal
- batch process entire series
- smart page splitting for double spreads
- auto contrast for e-ink displays
- resizes to your exact screen (no wasted pixels = faster loads)
- way smaller files without quality loss (more comics on device)
- terminal UI with mouse support

**actually fast:**
> tested with spread splitting & rotation enabled on kindle pw 11 (1236x1648)

| series | volumes | pages | size | epub | awz3/mobi |
|--------|---------|-------|------|------|-----------|
| dorohedoro | 23 | 4,647 | 2.5gb | 45s (103 page/s) | 1m 45s (44 page/s) |
| alice in borderland | 9 | 3,064 | 4.5gb | 55s (56 page/s) | 1m 17s (40 page/s) |
| naruto | 72 | 12,849 | 17.5gb | 4m (54 page/s) | 5m 34s (38 page/s) |

the mobi timings above used the previous kindlegen converter.

> for comparison: [kindle comic converter](https://github.com/ciromattia/kcc) takes 8+ minutes for alice in borderland and 29 minutes for naruto (5-6x slower) 

## prerequisites

### terminal
the blit-tui interface targets Unix terminals with the Kitty keyboard protocol, including
[ghostty](https://ghostty.org) and [kitty](https://sw.kovidgoyal.net/kitty/).
page previews use the Kitty graphics protocol. sixel previews and Windows are currently unsupported.
interface colors follow your terminal's theme.

### rust
see https://www.rust-lang.org/tools/install

## installation

```bash
cargo install --locked comically
```

from a checkout:

```bash
cargo run -p comically
cargo test --workspace
```

`core/` contains the `comically-core` processing library and `tui/` contains the `comically` terminal app.

## usage

```bash
comically [directory] [--output path]
```

defaults to current directory if no path provided. output defaults to `{directory}/comically/`.

### supported devices

**kindle** - paperwhite 11/12, oasis, scribe, basic  
**kobo** - clara hd/2e, libra 2, sage, elipsa  
**remarkable** - 2  
**other** - ipad mini/pro, onyx boox, pocketbook era

### output formats

- **mobi** - native dual MOBI7/KF8 for kindle, including HD images, with no external converter
- **epub** - universal e-reader format
- **cbz** - comic book archive (processed/optimized)

## acknowledgements

the native kindle writer adapts the comic format structures from [kindling](https://github.com/ciscoriordan/kindling). see [third party notices](core/THIRD_PARTY_NOTICES).

*inspired by the excellent work of [Kindle Comic Converter](https://github.com/ciromattia/kcc)*
