# comically reader

standalone e-ink comic & manga reader built with [blit](https://github.com/nicoburniske/blit), targeting jailbroken mediatek kindles (8bpp framebuffer via kual).

## features

- library browser with cover thumbnails and reading progress
- control center and settings overlays
- desktop simulator for local development

## running

```bash
# desktop simulator
nix run .#reader-sim

# build & deploy to kindle over mtp
nix run .#kindle-deploy
```

run `nix flake show` for the rest of the nix commands.
