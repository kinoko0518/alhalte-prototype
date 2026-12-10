{
  description = "Alhalte - self-hosted VTT (v2)";

  inputs = {
    nixpkgs.url = "github:nixos/nixpkgs/nixos-unstable";
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    flake-utils.url = "github:numtide/flake-utils";
    crane.url = "github:ipetkov/crane";
  };

  outputs = { self, nixpkgs, fenix, crane, flake-utils, ... }:
    flake-utils.lib.eachDefaultSystem (system:
      let
        pkgs = import nixpkgs { inherit system; };
        fx = fenix.packages.${system};
        toolchain = fx.combine [
          fx.stable.cargo
          fx.stable.rustc
          fx.stable.clippy
          fx.stable.rustfmt
          fx.stable.rust-src
          fx.stable.rust-analyzer
          fx.targets.wasm32-unknown-unknown.stable.rust-std
        ];
        llvm = pkgs.llvmPackages;
      in
      {
        devShells.default = pkgs.mkShell {
          packages = [
            toolchain
            pkgs.pkg-config
            pkgs.openssl
            pkgs.sqlite
            # Rust WASM tooling (orfevre)
            pkgs.wasm-pack
            pkgs.wasm-bindgen-cli
            pkgs.binaryen
            pkgs.wabt
            llvm.clang-unwrapped
            llvm.lld
            llvm.llvm
            # C++ / Luau / Emscripten tooling (jargon)
            pkgs.emscripten
            pkgs.cmake
            pkgs.ninja
            pkgs.luau
            # Web tooling (Argenterie)
            pkgs.nodejs_22
            pkgs.pnpm
            # Utilities
            pkgs.git
            pkgs.jq
            pkgs.curl
            pkgs.zip
            pkgs.unzip
          ];

          LUAU_SRC = "${pkgs.luau.src}";
          CC_wasm32_unknown_unknown = "${llvm.clang-unwrapped}/bin/clang";
          AR_wasm32_unknown_unknown = "${llvm.llvm}/bin/llvm-ar";
          CFLAGS_wasm32_unknown_unknown = "--target=wasm32-unknown-unknown";
        };
      });
}
