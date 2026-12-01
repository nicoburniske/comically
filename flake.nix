{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = {
    self,
    nixpkgs,
    fenix,
    ...
  }: let
    forAllSystems = nixpkgs.lib.genAttrs [
      "aarch64-darwin"
      "aarch64-linux"
      "x86_64-linux"
    ];
    perSystem = f:
      forAllSystems (system: let
        pkgs = nixpkgs.legacyPackages.${system};
        fenixPkgs = fenix.packages.${system};
        rust = fenixPkgs.combine [
          (fenixPkgs.complete.withComponents [
            "cargo"
            "clippy"
            "rust-analyzer"
            "rust-src"
            "rustc"
            "rustfmt"
          ])
          fenixPkgs.targets.armv7-unknown-linux-musleabihf.latest.rust-std
        ];
        reader = import ./reader/module.nix {inherit self pkgs rust;};
      in
        f {inherit pkgs rust reader;});
  in {
    devShells = perSystem ({
      pkgs,
      rust,
      reader,
    }: {
      default = pkgs.mkShell (reader.shellEnv
        // {
          packages =
            [
              rust
              pkgs.nasm
              pkgs.pkg-config
            ]
            ++ reader.shellPackages;

          RUST_SRC_PATH = "${rust}/lib/rustlib/src/rust/library";
        });
    });

    apps = perSystem ({
      pkgs,
      reader,
      ...
    }: let
      splash = pkgs.writeScriptBin "splash" ''
        #!${pkgs.nushell}/bin/nu
        (
          ^${pkgs.imagemagick}/bin/magick tui/assets/splash.jpg
            -grayscale Rec709Luma -threshold 60.7843137255%
            -filter Lanczos -resize 20% -depth 8 -strip tui/assets/splash-processed.png
        )
      '';
    in
      reader.apps
      // {
        splash = {
          type = "app";
          program = "${splash}/bin/splash";
        };
      });
  };
}
