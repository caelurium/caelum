{
  description = "Caelum development environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-26.05-darwin";

  outputs = { nixpkgs, ... }:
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
          pkgs = import nixpkgs { inherit system; };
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
            openssl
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
        in
        {
          default = pkgs.mkShell {
            packages = with pkgs; [
              cargo
              clippy
              gnumake
              pkg-config
              (python3.withPackages (p: [ p.asyncssh ]))
              rust-analyzer
              rustc
              rustfmt
              spock
            ] ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux (with pkgs; [
              dbus
              desktop-file-utils
              xdg-utils
            ]);

            buildInputs = pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux linuxLibraries;

            LD_LIBRARY_PATH = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux
              (pkgs.lib.makeLibraryPath linuxLibraries);
          };
        });
    };
}
