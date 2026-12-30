{
  description = "Caelum development environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.05-darwin";
  inputs.rust-overlay.url = "github:oxalica/rust-overlay";
  inputs.rust-overlay.inputs.nixpkgs.follows = "nixpkgs";

  outputs = { nixpkgs, rust-overlay, ... }:
    let
      systems = [
        "aarch64-darwin"
        "x86_64-darwin"
        "aarch64-linux"
        "x86_64-linux"
      ];
      forAllSystems = nixpkgs.lib.genAttrs systems;
    in
    {
      devShells = forAllSystems (system:
        let
          pkgs = import nixpkgs { inherit system; overlays = [ rust-overlay.overlays.default ]; };
          spockSources = {
            aarch64-darwin = {
              url = "https://github.com/leostera/spock/releases/download/v0.13.0/spock-aarch64-apple-darwin.tar.gz";
              sha256 = "f3f295a930289638637a91cd6870f14bbe94c718957e8858905cc8a118b4f147";
            };
            x86_64-darwin = {
              url = "https://github.com/leostera/spock/releases/download/v0.13.0/spock-x86_64-apple-darwin.tar.gz";
              sha256 = "4c83ce3391c78ccb37fcb3a07e40a8b8454c0eaa4f988c0c6408d38e874af93e";
            };
            x86_64-linux = {
              url = "https://github.com/leostera/spock/releases/download/v0.13.0/spock-x86_64-unknown-linux-musl.tar.gz";
              sha256 = "39376294f2be3d9941abfba63be657b356c8475687f0330fe99413e66aaba8d2";
            };
            aarch64-linux = {
              url = "https://github.com/leostera/spock/releases/download/v0.13.0/spock-aarch64-unknown-linux-musl.tar.gz";
              sha256 = "4bd6b9387ee45ecf392688ae3e8c53a33c140908ea7500fce2d76a7cf4d5bee4";
            };
          };
          spock = pkgs.stdenvNoCC.mkDerivation {
            pname = "spock";
            version = "0.13.0";
            src = pkgs.fetchurl spockSources.${system};
            sourceRoot = ".";
            installPhase = ''
              install -Dm755 spock $out/bin/spock
            '';
          };
          linuxLibraries = with pkgs; [
            fontconfig
            libxkbcommon
            libX11
            libXcursor
            libXfixes
            libXi
            libXrandr
            libxcb
            vulkan-loader
            wayland
          ];
          linuxTestSession = pkgs.writeShellScript "caelum-test-session" ''
            set -eu
            if [[ -z ''${XDG_RUNTIME_DIR:-} ]]; then
              XDG_RUNTIME_DIR=$(mktemp -d)
              export XDG_RUNTIME_DIR
              trap 'rm -rf "$XDG_RUNTIME_DIR"' EXIT
            fi
            # Headless builders may have a Vulkan loader but no system ICD.
            if [[ -z ''${VK_DRIVER_FILES:-} && -z ''${VK_ICD_FILENAMES:-} ]]; then
              shopt -s failglob
              drivers=(${pkgs.mesa.out}/share/vulkan/icd.d/lvp_icd*.json)
              export VK_DRIVER_FILES="''${drivers[0]}"
            fi
            ${pkgs.dbus}/bin/dbus-run-session \
              --config-file=${pkgs.dbus}/share/dbus-1/session.conf -- "$@"
          '';
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [
              (rust-bin.fromRustupToolchainFile ./rust-toolchain.toml)
              gnumake
              pkg-config
              (python3.withPackages (p: [ p.asyncssh ]))
              rust-analyzer
              spock
            ] ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux (with pkgs; [
              dbus
              desktop-file-utils
              openssh
              xdg-utils
            ]);

            buildInputs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux linuxLibraries;

            LD_LIBRARY_PATH = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux
              (pkgs.lib.makeLibraryPath linuxLibraries);
            TEST_SESSION = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux
              "${linuxTestSession}";
          };
        });
    };
}
