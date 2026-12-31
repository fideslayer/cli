{
  description = "The FidesLayer command line";

  # `openapi.json` links into the `registry` submodule.
  inputs.self.submodules = true;
  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "aarch64-darwin" "x86_64-darwin" "x86_64-linux" "aarch64-linux" ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "fideslayer";
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
          src = ./.;
          # aws-lc-sys (through ureq's TLS stack) builds AWS-LC from source here.
          # The nixpkgs cargo setup hook exports AWS_LC_SYS_USE_SYSTEM=1, so set it again before the build.
          preBuild = "export AWS_LC_SYS_USE_SYSTEM=0";
          nativeBuildInputs = [ pkgs.cmake ];
          # sanitize() in merge-check.sh needs perl or iconv to keep UTF-8; the test checks that on the Nix sandbox PATH.
          nativeCheckInputs = [ pkgs.perl ];
          cargoLock = {
            lockFile = ./Cargo.lock;
            # Fetches the git dependencies pinned in Cargo.lock. No hash needed.
            allowBuiltinFetchGit = true;
          };
        };
      });

      apps = forAllSystems (pkgs: {
        default = {
          type = "app";
          program = "${self.packages.${pkgs.stdenv.hostPlatform.system}.default}/bin/fideslayer";
        };
      });
    };
}
