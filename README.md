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

comically is a blazing fast manga & comic optimizer built for e-ink displays. preview pages right in your terminal, tweak the settings, then convert entire series in minutes, not hours. about 5x faster than [kindle comic converter](https://github.com/ciromattia/kcc).

**features:**

- live image previews in your terminal
- batch process entire series
- smart page splitting for double spreads
- auto contrast for e-ink displays
- resizes to your exact screen
- way smaller files without quality loss
- native mobi output

## installation

```bash
cargo install --locked comically
```

needs a terminal with kitty graphics support, like [ghostty](https://ghostty.org) or [kitty](https://sw.kovidgoyal.net/kitty/).

## usage

```bash
comically [directory] [--output path]
```

defaults to current directory if no path provided. output defaults to `{directory}/comically/`.

### supported devices

**kindle** - paperwhite 11/12, oasis, scribe, basic\
**kobo** - clara hd/2e, libra 2, sage, elipsa\
**remarkable** - 2\
**other** - ipad mini/pro, onyx boox, pocketbook era

### output formats

- **mobi** - kindle
- **epub** - universal e-reader format
- **cbz** - comic book archive

## reader

comically also includes a standalone e-ink comic & manga reader in [`reader/`](reader/README.md), built on [blit](https://github.com/nicoburniske/blit) for jailbroken kindles (via kual) with a desktop simulator.

## acknowledgements

the mobi writer adapts structures from [kindling](https://github.com/ciscoriordan/kindling). see [third party notices](core/THIRD_PARTY_NOTICES).

_inspired by the excellent work of [Kindle Comic Converter](https://github.com/ciromattia/kcc)_
