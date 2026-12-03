# comically optimizer

fast terminal UI for previewing and batch-converting manga and comics for e-readers, built with [blit](https://github.com/nicoburniske/blit) (~5x faster than [kindle comic converter](https://github.com/ciromattia/kcc)).

![preview](https://github.com/nicoburniske/comically/blob/main/assets/preview.png?raw=true)

## features

- live image previews in your terminal
- batch process entire series
- smart page splitting for double spreads
- auto contrast for e-ink displays
- resizes to your exact screen
- smaller files without quality loss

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

## supported devices

**kindle** - paperwhite 11/12, oasis, scribe, basic\
**kobo** - clara hd/2e, libra 2, sage, elipsa\
**remarkable** - 2\
**other** - ipad mini/pro, onyx boox, pocketbook era

## output formats

- **mobi** - kindle
- **epub** - universal e-reader format
- **cbz** - comic book archive
