{
  description = "Morph — a plugin-driven file explorer";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs = { self, nixpkgs, rust-overlay }:
    let
      # The initial build targets x86_64 Linux and x86_64 Windows.
      systems = [ "x86_64-linux" ];
      forAllSystems = nixpkgs.lib.genAttrs systems;

      mkPkgs = system: import nixpkgs {
        inherit system;
        overlays = [ (import rust-overlay) ];
      };

      rustToolchain = pkgs: pkgs.rust-bin.stable.latest.default.override {
        targets = [
          "x86_64-unknown-linux-gnu"
          "x86_64-pc-windows-gnu"
        ];
      };

      nativeBuildDependencies = pkgs: with pkgs; [
        pkg-config
        cmake
        ninja
        git
      ];

      runtimeDependencies = pkgs: with pkgs; [
        # Windowing and input
        libx11
        libxcursor
        libxi
        libxrandr
        libxext
        libxrender
        libxfixes
        libxcb
        libxkbcommon
        wayland
        wayland-protocols

        # Graphics
        libGL
        vulkan-loader
        mesa

        # Text and fonts
        fontconfig
        freetype

        # Audio and device input
        alsa-lib
        udev

        # TLS and crypto
        openssl
      ];

      linuxDependencies = pkgs:
        nativeBuildDependencies pkgs ++ runtimeDependencies pkgs;
    in {
      devShells = forAllSystems (system:
        let
          pkgs = mkPkgs system;
          rust = rustToolchain pkgs;
          mingw = pkgs.pkgsCross.mingwW64;
          linuxDeps = linuxDependencies pkgs;
        in {
          default = pkgs.mkShell {
            packages = [ rust pkgs.cargo-nextest ] ++ linuxDeps;

            shellHook = ''
              export RUST_BACKTRACE=1
              export LD_LIBRARY_PATH="${pkgs.lib.makeLibraryPath linuxDeps}:''${LD_LIBRARY_PATH:-}"
            '';
          };

          # Cross-compilation shell for the Windows GNU target.
          cross = pkgs.mkShell {
            packages = [
              rust
              pkgs.pkg-config
              pkgs.cmake
              pkgs.ninja
              pkgs.git
              pkgs.zip
              mingw.stdenv.cc
            ];

            CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER =
              "${mingw.stdenv.cc}/bin/x86_64-w64-mingw32-gcc";
            CC_x86_64_pc_windows_gnu =
              "${mingw.stdenv.cc}/bin/x86_64-w64-mingw32-gcc";
            AR_x86_64_pc_windows_gnu =
              "${mingw.stdenv.cc}/bin/x86_64-w64-mingw32-ar";

            shellHook = ''
              export RUST_BACKTRACE=1
              export PKG_CONFIG_ALLOW_CROSS=1
            '';
          };
        });

      packages = forAllSystems (system:
        let
          pkgs = mkPkgs system;
        in {
          default = pkgs.rustPlatform.buildRustPackage {
            pname = "morph";
            version = "0.1.0";
            src = ./.;
            cargoLock.lockFile = ./Cargo.lock;

            nativeBuildInputs = nativeBuildDependencies pkgs;
            buildInputs = runtimeDependencies pkgs;

            meta = with pkgs.lib; {
              description = "A plugin-driven file explorer";
              license = licenses.mit;
              platforms = platforms.linux;
              mainProgram = "morph";
            };
          };
        });

      apps = forAllSystems (system: {
        default = {
          type = "app";
          program = "${self.packages.${system}.default}/bin/morph";
          meta = {
            description = "A plugin-driven file explorer";
          };
        };
      });

      checks = forAllSystems (system: {
        default = self.packages.${system}.default;
      });
    };
}
