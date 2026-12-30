# Verus, the Rust verifier, with its formatter and a check of how much the proofs notice. Verus is
# the official release for each system, pinned by its SHA-256.
{ pkgs, inputs, lib, ... }:

let
  inherit (pkgs.stdenv.hostPlatform) isDarwin isLinux system;

  # The release that comes with the vstd the workspace pins; the two are raised together.
  verusVersion = "0.2026.11.22.1ce6a59";
  verusReleases = {
    x86_64-linux = { name = "x86-linux"; sha256 = "c955d5958877f4f907cce80aa996d4239a481984829d82e325938c7bf242b0db"; };
    aarch64-linux = { name = "arm64-linux"; sha256 = "69e059e0256cdfd48ce5f65b72b68dc54ac5c40e2878e07195dd87fb2b582c0e"; };
    x86_64-darwin = { name = "x86-macos"; sha256 = "9833442c8d402f329a1ea2cff0117e77e04009031260d6c88b8c771df1b69982"; };
    aarch64-darwin = { name = "arm64-macos"; sha256 = "8efd216b6d104bfa4fe946373fe7d260ad0db613c2c71d074744f1c91eda1e4d"; };
  };
  verusRelease = verusReleases.${system};

  # Verus links against the rustc it was released with, so the wrappers put this toolchain first on
  # their own PATH. The shell's `rustc` stays the one devenv provides.
  verusRust = (pkgs.extend inputs.rust-overlay.overlays.default).rust-bin.stable."1.100.0".minimal;

  verus = pkgs.stdenv.mkDerivation {
    pname = "verus";
    version = verusVersion;
    src = pkgs.fetchurl {
      url = "https://github.com/verus-lang/verus/releases/download/release%2F${verusVersion}/verus-${verusVersion}-${verusRelease.name}.zip";
      inherit (verusRelease) sha256;
    };
    nativeBuildInputs = [ pkgs.unzip pkgs.makeWrapper ] ++ lib.optionals isLinux [ pkgs.autoPatchelfHook ];
    buildInputs = lib.optionals isLinux [ pkgs.stdenv.cc.cc.lib pkgs.zlib ];
    # rust_verify and cargo-verus load librustc_driver from the toolchain at run time.
    autoPatchelfIgnoreMissingDeps = true;
    # macOS refuses to start a program that changed after it was signed.
    dontStrip = isDarwin;
    installPhase = ''
      runHook preInstall
      mkdir -p $out/lib/verus $out/bin
      cp -r . $out/lib/verus
      chmod +x $out/lib/verus/verus $out/lib/verus/cargo-verus $out/lib/verus/rust_verify $out/lib/verus/z3
      # VERUS_USE_RUSTUP=0 stops the wrappers from asking rustup for a toolchain; the Z3 path is the
      # bundled solver. The C compiler inherits the library path; on macOS only the fallback keeps it
      # on its own LLVM.
      for tool in verus cargo-verus; do
        makeWrapper $out/lib/verus/$tool $out/bin/$tool \
          --set VERUS_USE_RUSTUP 0 \
          --set VERUS_Z3_PATH $out/lib/verus/z3 \
          --prefix PATH : ${verusRust}/bin \
          --prefix ${if isDarwin then "DYLD_FALLBACK_LIBRARY_PATH" else "LD_LIBRARY_PATH"} : ${verusRust}/lib
      done
      runHook postInstall
    '';
    meta = {
      description = "Verus ${verusVersion}: a verifier for Rust, with Z3 and vstd bundled";
      homepage = "https://github.com/verus-lang/verus";
      license = lib.licenses.mit;
      platforms = lib.attrNames verusReleases;
    };
  };

  # The .crate tarball as crates.io serves it; its SHA-256 is the crates.io checksum.
  crateSource = pname: version: sha256: pkgs.fetchurl {
    name = "${pname}-${version}.tar.gz";
    url = "https://static.crates.io/crates/${pname}/${pname}-${version}.crate";
    inherit sha256;
  };

  verusfmt = pkgs.rustPlatform.buildRustPackage {
    pname = "verusfmt";
    version = "0.7.5";
    src = crateSource "verusfmt" "0.7.5" "2777f2d3022f08e21467ad8586d2facbfe2b1c34a77a4e616a6f69cdc9914f2d";
    cargoHash = "sha256-bwIkhxnDI8eiFSFPUltCVF5xEi71vlaChpOnsDYLdWk=";
    # nixpkgs builds aws-lc-sys against the system library, so the build needs it and pkg-config.
    nativeBuildInputs = [ pkgs.pkg-config ];
    buildInputs = [ pkgs.aws-lc ];
    meta.license = lib.licenses.mit;
  };

  # cargo-mutants changes one thing at a time in the Rust code and asks `cargo test` whether anyone
  # notices. Given this Cargo, it asks the proofs.
  proofsAsTests = pkgs.writeShellScript "cargo-with-proofs-as-tests" ''
    case "$1 ''${2:-}" in
      # Whether the changed code compiles at all; a change that does not is not counted.
      "test --no-run") exec cargo check -p "$PROVED_CRATE" ;;
      test\ *) exec cargo verus verify -p "$PROVED_CRATE" -- --no-cheating ;;
      *) exec cargo "$@" ;;
    esac
  '';
in
{
  packages = [
    verus
    verusfmt
    pkgs.cargo-mutants
  ];

  # `prove` checks every crate of the workspace whose Cargo.toml says
  # `[package.metadata.verus] verify = true`; `prove CRATE...` only those. The first pass also
  # proves the libraries, which refuse --no-cheating; the second refuses every assumed statement in
  # our own code. Its own build folder: Verus compiles with the Rust it was released with.
  scripts.prove.description = "prove every crate marked for Verus, refusing assumed statements";
  scripts.prove.exec = ''
    set -euo pipefail
    cd "$DEVENV_ROOT"
    export CARGO_TARGET_DIR=''${CARGO_TARGET_DIR:-$DEVENV_ROOT/target/verus}
    [ $# -gt 0 ] || set -- $(cargo metadata --no-deps --format-version 1 |
      ${pkgs.jq}/bin/jq -r '.packages[] | select(.metadata.verus.verify?) | .name')
    for crate in "$@"; do
      cargo verus verify -p "$crate"
      # Cargo would answer from its cache, and nothing would be checked.
      cargo clean -p "$crate" --quiet 2> /dev/null
      cargo verus verify -p "$crate" -- --no-cheating
    done
  '';

  # `proof-faults CRATE` lists the changes to the code that the proofs do not notice (exit 2), each
  # of them a missing property or a change that makes no difference. Further arguments go to
  # cargo-mutants.
  scripts.proof-faults.description = "list code changes the proofs of a crate do not notice";
  scripts.proof-faults.exec = ''
    set -euo pipefail
    cd "$DEVENV_ROOT"
    export PROVED_CRATE=''${1:?usage: proof-faults CRATE [cargo-mutants options]}
    shift
    # The unchanged code first: it proves the libraries, which refuse --no-cheating, and stops on a
    # broken proof.
    cargo verus verify -p "$PROVED_CRATE"
    export CARGO_TARGET_DIR=''${CARGO_TARGET_DIR:-$DEVENV_ROOT/target/verus}
    CARGO=${proofsAsTests} exec cargo-mutants mutants -p "$PROVED_CRATE" --output "$CARGO_TARGET_DIR" "$@"
  '';
}
