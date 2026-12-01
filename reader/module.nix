{
  self,
  pkgs,
  rust,
}: let
  gitRev = self.shortRev or self.dirtyShortRev or "unknown";
  mtpInputs = [
    pkgs.android-file-transfer
    pkgs.coreutils
  ];
  kindleInputs = [rust] ++ mtpInputs;
  simInputs =
    [
      rust
      pkgs.coreutils
    ]
    ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
      pkgs.pkg-config
      pkgs.fontconfig
    ];
  linuxLibs = pkgs.lib.makeLibraryPath (with pkgs; [
    fontconfig
    libxkbcommon
    wayland
    libx11
    libxcursor
    libxi
    libxrandr
    vulkan-loader
  ]);
  fontRegular = "${pkgs.ibm-plex}/share/fonts/opentype/IBMPlexSans-Regular.otf";
  fontBold = "${pkgs.ibm-plex}/share/fonts/opentype/IBMPlexSans-Bold.otf";
  shApp = name: description: runtimeInputs: text: {
    type = "app";
    meta.description = description;
    program = "${pkgs.writeShellApplication {
      inherit name runtimeInputs;
      text = ''
        export COMICALLY_FONT_REGULAR="${fontRegular}"
        export COMICALLY_FONT_BOLD="${fontBold}"
        export COMICALLY_GIT_REV="${gitRev}"
        ${text}
      '';
    }}/bin/${name}";
  };
in {
  shellPackages =
    [
      pkgs.android-file-transfer
      pkgs.ibm-plex
    ]
    ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
      pkgs.fontconfig
    ];

  shellEnv = {
    COMICALLY_FONT_REGULAR = fontRegular;
    COMICALLY_FONT_BOLD = fontBold;
    COMICALLY_GIT_REV = gitRev;
  };

  apps = {
    kindle-build = shApp "kindle-build" "build armv7 binary and stage kual extension" kindleInputs ''
      cd reader
      cargo build --release --target armv7-unknown-linux-musleabihf
      mkdir -p kual/comically/bin
      cp -f target/armv7-unknown-linux-musleabihf/release/comically-reader kual/comically/bin/comically-reader
      echo "staged reader/kual/comically/bin/comically-reader"
    '';

    kindle-deploy = shApp "kindle-deploy" "build and deploy kual extension to kindle over mtp" kindleInputs ''
      cd reader
      cargo build --release --target armv7-unknown-linux-musleabihf
      mkdir -p kual/comically/bin
      cp -f target/armv7-unknown-linux-musleabihf/release/comically-reader kual/comically/bin/comically-reader
      dir="$PWD/kual/comically"
      echo "uploading comically..."
      aft-mtp-cli -b >/dev/null 2>&1 <<EOF || true
      cd extensions
      mkdir comically
      EOF
      aft-mtp-cli -b >/dev/null <<EOF
      cd extensions
      cd comically
      put $dir/config.xml config.xml
      put $dir/menu.json menu.json
      put $dir/run.sh run.sh
      put $dir/bin/comically-reader comically-reader
      EOF
      echo "deployed /mnt/us/extensions/comically"
    '';

    kindle-logs = shApp "kindle-logs" "fetch comically.log from kindle over mtp" mtpInputs ''
      tmp="$(mktemp --suffix .log)"
      trap 'rm -f "$tmp"' EXIT
      aft-mtp-cli -b >/dev/null <<EOF
      cd extensions
      cd comically
      get comically.log $tmp
      EOF
      cat "$tmp"
    '';

    reader-sim = shApp "reader-sim" "run desktop e-ink simulator" simInputs ''
      ${pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
        export LD_LIBRARY_PATH="${linuxLibs}"
      ''}
      cd reader
      exec cargo run --release -- "$@"
    '';
  };
}
