# Verus, the Rust verifier, with its formatter and a check of how much the proofs notice. Verus is
# the official x86_64 Linux release, pinned by its SHA-256; other systems evaluate without it.
{ pkgs, inputs, lib, ... }:

let
  # The release that comes with the vstd the workspace pins; the two are raised together.
  verusVersion = "0.2026.11.22.1ce6a59";

  # Verus links against the rustc it was released with, so the wrappers put this toolchain first on
  # their own PATH. The shell's `rustc` stays the one devenv provides.
  verusRust = (pkgs.extend inputs.rust-overlay.overlays.default).rust-bin.stable."1.100.0".minimal;

  verus = pkgs.stdenv.mkDerivation {
    pname = "verus";
    version = verusVersion;
    src = pkgs.fetchurl {
      url = "https://github.com/verus-lang/verus/releases/download/release%2F${verusVersion}/verus-${verusVersion}-x86-linux.zip";
      sha256 = "c955d5958877f4f907cce80aa996d4239a481984829d82e325938c7bf242b0db";
    };
    nativeBuildInputs = [ pkgs.unzip pkgs.autoPatchelfHook pkgs.makeWrapper ];
    buildInputs = [ pkgs.stdenv.cc.cc.lib pkgs.zlib ];
    # rust_verify and cargo-verus load librustc_driver from the toolchain at run time.
    autoPatchelfIgnoreMissingDeps = true;
    installPhase = ''
      runHook preInstall
      mkdir -p $out/lib/verus $out/bin
      cp -r . $out/lib/verus
      chmod +x $out/lib/verus/verus $out/lib/verus/cargo-verus $out/lib/verus/rust_verify $out/lib/verus/z3
      # VERUS_USE_RUSTUP=0 stops the wrappers from asking rustup for a toolchain; the Z3 path is the
      # bundled solver.
      for tool in verus cargo-verus; do
        makeWrapper $out/lib/verus/$tool $out/bin/$tool \
          --set VERUS_USE_RUSTUP 0 \
          --set VERUS_Z3_PATH $out/lib/verus/z3 \
          --prefix PATH : ${verusRust}/bin \
          --prefix LD_LIBRARY_PATH : ${verusRust}/lib
      done
      runHook postInstall
    '';
    meta = {
      description = "Verus ${verusVersion}: a verifier for Rust, with Z3 and vstd bundled";
      homepage = "https://github.com/verus-lang/verus";
      license = lib.licenses.mit;
      platforms = [ "x86_64-linux" ];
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
    verusfmt
    pkgs.cargo-mutants
  ] ++ lib.optionals (pkgs.stdenv.hostPlatform.system == "x86_64-linux") [ verus ];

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
