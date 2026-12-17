{
  description = "Turn plain language into shell commands interactively or in a pipeline with your own AI API key";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";

  outputs =
    { self, nixpkgs }:
    let
      inherit (nixpkgs) lib;
      manifest = (lib.importTOML ./Cargo.toml).package;

      supportedSystems = [
        "aarch64-darwin"
        "aarch64-linux"
        "x86_64-linux"
      ];

      forEachSystem =
        buildForSystem:
        lib.genAttrs supportedSystems (system: buildForSystem nixpkgs.legacyPackages.${system});

      package =
        pkgs:
        pkgs.rustPlatform.buildRustPackage {
          pname = manifest.name;
          inherit (manifest) version;

          src = lib.fileset.toSource {
            root = ./.;
            fileset = lib.fileset.unions [
              ./Cargo.lock
              ./Cargo.toml
              ./clippy.toml
              ./deny.toml
              ./README.md
              ./src
              ./tests
            ];
          };

          cargoLock.lockFile = ./Cargo.lock;

          nativeBuildInputs = [ pkgs.pkg-config ];
          buildInputs = [ pkgs.aws-lc ];

          nativeCheckInputs = with pkgs; [
            bashInteractive
            fish
            zsh
          ];

          __darwinAllowLocalNetworking = true;

          meta = {
            inherit (manifest) description;
            homepage = manifest.repository;
            license = lib.licenses.gpl3Plus;
            mainProgram = manifest.name;
            platforms = supportedSystems;
          };
        };

      formatter =
        pkgs:
        pkgs.treefmt.withConfig {
          runtimeInputs = [ pkgs.git ];

          settings = {
            tree-root-file = "flake.nix";
            walk = "git";
            on-unmatched = "debug";

            formatter = {
              nix = {
                command = lib.getExe pkgs.nixfmt;
                includes = [ "*.nix" ];
              };

              rust = {
                command = lib.getExe' pkgs.rustfmt "rustfmt";
                includes = [ "*.rs" ];
              };

              toml = {
                command = lib.getExe pkgs.tombi;
                options = [
                  "format"
                  "--offline"
                ];
                includes = [ "*.toml" ];
              };
            };
          };
        };

      lintTools =
        pkgs: with pkgs; [
          cargo-deny
          cargo-shear
          clippy
        ];

      lintCheck =
        pkgs:
        (package pkgs).overrideAttrs (previousAttrs: {
          pname = "${previousAttrs.pname}-lint";

          nativeBuildInputs = previousAttrs.nativeBuildInputs ++ lintTools pkgs;

          buildPhase = ''
            runHook preBuild

            cargo clippy --all-targets --offline -- --deny warnings
            cargo shear --frozen --deny-warnings
            cargo deny --offline check bans licenses sources

            runHook postBuild
          '';

          doCheck = false;
          installPhase = "touch $out";
          dontFixup = true;
        });

      workflowLintCheck =
        pkgs:
        pkgs.runCommand "check-workflow-lint" { nativeBuildInputs = [ pkgs.actionlint ]; } ''
          cd ${self}
          actionlint .github/workflows/*.yaml
          touch "$out"
        '';

      workflowPinsCheck =
        pkgs:
        pkgs.runCommand "check-workflow-pins"
          {
            nativeBuildInputs = with pkgs; [
              pinact
              writableTmpDirAsHomeHook
            ];
          }
          ''
            cd ${self}
            pinact run --fix=false --no-api
            touch "$out"
          '';

      workflowSecurityCheck =
        pkgs:
        pkgs.runCommand "check-workflow-security" { nativeBuildInputs = [ pkgs.zizmor ]; } ''
          cd ${self}
          zizmor --offline --strict-collection .github/workflows/
          touch "$out"
        '';
    in
    {
      packages = forEachSystem (pkgs: {
        default = package pkgs;
      });

      formatter = forEachSystem formatter;

      checks = forEachSystem (pkgs: {
        package = package pkgs;
        format = (formatter pkgs).check self;
        lint = lintCheck pkgs;
        workflow-lint = workflowLintCheck pkgs;
        workflow-pins = workflowPinsCheck pkgs;
        workflow-security = workflowSecurityCheck pkgs;
      });

      devShells = forEachSystem (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ (package pkgs) ];

          packages =
            lintTools pkgs
            ++ (with pkgs; [
              (formatter pkgs)
              actionlint
              bashInteractive
              fish
              pinact
              rust-analyzer
              rustfmt
              zizmor
              zsh
            ]);
        };
      });
    };
}
