{
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
    utils.url = "github:numtide/flake-utils";
    fenix.url = "github:nix-community/fenix";
  };

  outputs =
    {
      nixpkgs,
      fenix,
      utils,
      ...
    }:
    utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = import nixpkgs { inherit system; };
        fx = fenix.packages.${system};
        rust-toolchain = fx.stable.withComponents [
          "cargo"
          "clippy"
          "rust-analyzer"
          "rust-src"
          "rustc"
          "rustfmt"
        ];
      in
      {
        devShells.default = pkgs.mkShell {
          buildInputs = [ pkgs.libiconv ];
          nativeBuildInputs = [
            rust-toolchain
            pkgs.cargo-tauri
            # Decodes the H2D's RTSPS camera stream.
            pkgs.ffmpeg-headless
          ];
          shellHook = ''
            export BAMBU_MONITOR_FFMPEG=${pkgs.ffmpeg-headless}/bin/ffmpeg
          '';
        };
      }
    );
}
