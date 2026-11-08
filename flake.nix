{
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = {nixpkgs, ...}: let
    forAllSystems = nixpkgs.lib.genAttrs [
      "aarch64-darwin"
      "aarch64-linux"
      "x86_64-linux"
    ];
  in {
    devShells = forAllSystems (system: let
      pkgs = nixpkgs.legacyPackages.${system};
    in {
      default = pkgs.mkShell {
        packages = with pkgs; [
          cargo
          clippy
          rust-analyzer
          rustc
          rustfmt
          nasm
          pkg-config
        ];

        RUST_SRC_PATH = "${pkgs.rustPlatform.rustLibSrc}";
      };
    });

    apps = forAllSystems (system: let
      pkgs = nixpkgs.legacyPackages.${system};
      splash = pkgs.writeScriptBin "splash" ''
        #!${pkgs.nushell}/bin/nu
        (
          ^${pkgs.imagemagick}/bin/magick tui/assets/splash.jpg
            -grayscale Rec709Luma -threshold 60.7843137255%
            -filter Lanczos -resize 20% -depth 8 -strip tui/assets/splash-processed.png
        )
      '';
    in {
      splash = {
        type = "app";
        program = "${splash}/bin/splash";
      };
    });
  };
}
