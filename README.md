# comically

<div align="center">
    <i>manga & comic optimizer and e-ink reader</i>
</div>

<br>

![preview](https://github.com/nicoburniske/comically/blob/main/assets/preview.png?raw=true)

<div align="center">

[![Crates.io](https://img.shields.io/crates/v/comically?style=flat-square)](https://crates.io/crates/comically)
[![License](https://img.shields.io/crates/l/comically?style=flat-square)](https://github.com/nicoburniske/comically/blob/main/LICENSE)

</div>

a rust toolkit for reading manga and comics on e-ink displays, built with [blit](https://github.com/nicoburniske/blit).

- **[optimizer](tui/README.md)** (`tui/`) — fast terminal UI for previewing and batch-converting series for e-readers (~5x faster than [kindle comic converter](https://github.com/ciromattia/kcc))
- **[reader](reader/README.md)** (`reader/`) — standalone e-ink comic & manga reader for jailbroken kindles, with a desktop simulator
- **core** (`core/`) — shared comic processing and native mobi, epub, and cbz generation

## acknowledgements

the mobi writer adapts structures from [kindling](https://github.com/ciscoriordan/kindling). see [third party notices](core/THIRD_PARTY_NOTICES).

_inspired by the excellent work of [Kindle Comic Converter](https://github.com/ciromattia/kcc)_
