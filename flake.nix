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
    let
      perSystem = flake-utils.lib.eachDefaultSystem (system:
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
          craneLib = (crane.mkLib pkgs).overrideToolchain (_: toolchain);

          rustSrc = pkgs.lib.cleanSourceWith {
            src = ./.;
            filter = path: type:
              (craneLib.filterCargoSources path type)
              || (builtins.match ".*\\.toml$" path != null)
              || (builtins.match ".*\\.luau$" path != null);
          };

          commonRustArgs = {
            src = rustSrc;
            strictDeps = true;
            pname = "alhalte";
            version = "0.2.0";
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = [ pkgs.openssl pkgs.sqlite ];
          };

          cargoArtifacts = craneLib.buildDepsOnly commonRustArgs;

          alht = craneLib.buildPackage (commonRustArgs // {
            inherit cargoArtifacts;
            pname = "alht";
            cargoExtraArgs = "-p alhalte-bistrot";
            doCheck = false;
          });

          alhalte-web = pkgs.stdenv.mkDerivation (finalAttrs: {
            pname = "alhalte-argenterie";
            version = "0.2.0";
            src = pkgs.lib.fileset.toSource {
              root = ./.;
              fileset = pkgs.lib.fileset.unions [
                ./web
                ./jargon/official
              ];
            };
            sourceRoot = "source/web";

            nativeBuildInputs = [
              pkgs.nodejs_22
              pkgs.pnpm
              pkgs.pnpmConfigHook
            ];

            pnpmDeps = pkgs.fetchPnpmDeps {
              inherit (finalAttrs) pname version;
              src = ./web;
              fetcherVersion = 4;
              hash = "sha256-cjY93b67GGED3wRQLw9CtJQ4lQHjmUJVWaJgdjYFp5o=";
            };

            buildPhase = ''
              runHook preBuild
              pnpm --dir alhalte-argenterie run build:app
              runHook postBuild
            '';

            installPhase = ''
              runHook preInstall
              mkdir -p "$out"
              cp -r alhalte-argenterie/dist-app/. "$out/"
              runHook postInstall
            '';
          });

          alhalte = pkgs.symlinkJoin {
            name = "alhalte-0.2.0";
            paths = [ alht ];
            postBuild = ''
              mkdir -p "$out/share/alhalte"
              ln -s "${alhalte-web}" "$out/share/alhalte/web"
            '';
            meta.mainProgram = "alht";
          };
        in
        {
          packages = {
            inherit alht alhalte-web alhalte;
            default = alhalte;
          };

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
    in
    perSystem // {
      nixosModules.default = { config, lib, pkgs, ... }:
        let
          cfg = config.services.alhalte;
          defaultPkg = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
          configToml = pkgs.writeText "Restaurant.toml" ''
            [restaurant]
            listen = "${cfg.listenAddress}:${toString cfg.port}"
            data-dir = "${cfg.dataDir}"
            web-root = "${cfg.package}/share/alhalte/web"
            secure-cookie = ${lib.boolToString cfg.secureCookie}

            [cellar]
            asset-policy = "${cfg.assetPolicy}"
            bindable-per-account = 1024
            inode-per-account = 2048
            meta-size-limit = 4

            [maitre-d]
            account-policy = "${cfg.accountPolicy}"
            room-policy = "${cfg.roomPolicy}"
            session-ttl-secs = 2592000
            banquette-limit = 256
            banquette-capacity = 4096
            banquette-idle-timeout = 900
            import-zip-limit = 64

            [banquette]
            backup-request-per-hour = 32

            [banquette.manifest]
            size-limit = 256

            [banquette.channel]
            append-size-limit = 64
            channel-size-limit = 20480
            channel-limit = 1024

            [banquette.state]
            flush-duration = 15000
            kv-limit = 1024
            delta-size-limit = 16
            snapshot-limit = 8192
            dirty-buffer = 32
          '';
        in
        {
          options.services.alhalte = {
            enable = lib.mkEnableOption "Alhalte self-hosted VTT server";

            package = lib.mkOption {
              type = lib.types.package;
              default = defaultPkg;
              description = "Alhalte package containing bin/alht and share/alhalte/web.";
            };

            listenAddress = lib.mkOption {
              type = lib.types.str;
              default = "127.0.0.1";
              description = "Listen address for alht.";
            };

            port = lib.mkOption {
              type = lib.types.port;
              default = 8998;
              description = "Local HTTP port for alht.";
            };

            dataDir = lib.mkOption {
              type = lib.types.str;
              default = "/var/lib/alhalte";
              description = "Persistent data directory for cellar, banquette, and maitre-d.";
            };

            secureCookie = lib.mkOption {
              type = lib.types.bool;
              default = true;
              description = "Set Secure flag on HttpOnly session cookies (true behind HTTPS Funnel).";
            };

            assetPolicy = lib.mkOption {
              type = lib.types.enum [ "public" "private" ];
              default = "public";
              description = "Cellar download access policy.";
            };

            accountPolicy = lib.mkOption {
              type = lib.types.enum [ "public" "private" ];
              default = "public";
              description = "Account registration policy.";
            };

            roomPolicy = lib.mkOption {
              type = lib.types.enum [ "public" "private" ];
              default = "public";
              description = "Room creation policy.";
            };

            pepperFile = lib.mkOption {
              type = lib.types.str;
              default = "/var/lib/alhalte/pepper";
              description = "Path to file containing ALHALTE_PEPPER (auto-generated if absent).";
            };

            tailscaleFunnel = {
              enable = lib.mkEnableOption "Tailscale Funnel exposure for Alhalte";

              port = lib.mkOption {
                type = lib.types.enum [ 443 8443 10000 ];
                default = 10000;
                description = "Public HTTPS port exposed by Tailscale Funnel.";
              };
            };
          };

          config = lib.mkIf cfg.enable {
            users.groups.alhalte = { };
            users.users.alhalte = {
              isSystemUser = true;
              group = "alhalte";
              home = cfg.dataDir;
              createHome = true;
            };

            systemd.tmpfiles.rules = [
              "d ${cfg.dataDir} 0750 alhalte alhalte -"
            ];

            systemd.services.alhalte = {
              description = "Alhalte Restaurant VTT Server";
              after = [ "network-online.target" ];
              wants = [ "network-online.target" ];
              wantedBy = [ "multi-user.target" ];
              serviceConfig = {
                User = "alhalte";
                Group = "alhalte";
                StateDirectory = "alhalte";
                StateDirectoryMode = "0750";
                UMask = "0077";
                Restart = "on-failure";
                RestartSec = "3s";
                NoNewPrivileges = true;
                PrivateTmp = true;
                ProtectSystem = "strict";
                ProtectHome = true;
                ReadWritePaths = [ cfg.dataDir ];
                ExecStart = pkgs.writeShellScript "start-alhalte" ''
                  set -euo pipefail
                  if [ ! -s "${cfg.pepperFile}" ]; then
                    umask 077
                    ${pkgs.openssl}/bin/openssl rand -hex 32 > "${cfg.pepperFile}"
                  fi
                  export ALHALTE_PEPPER
                  ALHALTE_PEPPER="$(cat "${cfg.pepperFile}")"
                  exec "${cfg.package}/bin/alht" serve "${configToml}"
                '';
              };
            };

            systemd.services.alhalte-gbgc = {
              description = "Alhalte garbage collection (cellar & banquette)";
              after = [ "alhalte.service" ];
              serviceConfig = {
                Type = "oneshot";
                User = "alhalte";
                Group = "alhalte";
                NoNewPrivileges = true;
                PrivateTmp = true;
                ProtectSystem = "strict";
                ProtectHome = true;
                ReadWritePaths = [ cfg.dataDir ];
                ExecStart = "${cfg.package}/bin/alht gbgc ${configToml}";
              };
            };

            systemd.timers.alhalte-gbgc = {
              description = "Daily Alhalte garbage collection timer";
              wantedBy = [ "timers.target" ];
              timerConfig = {
                OnCalendar = "daily";
                Persistent = true;
                RandomizedDelaySec = "30m";
              };
            };

            systemd.services.alhalte-tailscale-funnel = lib.mkIf cfg.tailscaleFunnel.enable {
              description = "Expose Alhalte over Tailscale Funnel HTTPS";
              after = [
                "tailscaled.service"
                "alhalte.service"
              ];
              wants = [
                "tailscaled.service"
                "alhalte.service"
              ];
              wantedBy = [ "multi-user.target" ];
              serviceConfig = {
                Type = "oneshot";
                RemainAfterExit = true;
                Restart = "on-failure";
                RestartSec = "3s";
                ExecStartPre = lib.mkDefault (
                  pkgs.writeShellScript "wait-for-tailscale-alhalte" ''
                    until ${pkgs.tailscale}/bin/tailscale status >/dev/null 2>&1; do
                      sleep 1
                    done
                  ''
                );
                ExecStart = "${pkgs.tailscale}/bin/tailscale funnel --bg --yes --https=${toString cfg.tailscaleFunnel.port} ${toString cfg.port}";
                ExecStop = "${pkgs.tailscale}/bin/tailscale funnel --yes --https=${toString cfg.tailscaleFunnel.port} off";
              };
            };
          };
        };
    };
}
