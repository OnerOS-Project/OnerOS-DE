{
  lib,
  stdenv,
  rustPlatform,
  linux-pam,
}:

let
  manifest = lib.importTOML ../Cargo.toml;
in
rustPlatform.buildRustPackage {
  pname = "oneros-de";
  inherit (manifest.workspace.package) version;

  # Only what the build needs. Above all, not `target`, which is huge.
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.toml
      ../LICENSE
      ../Cargo.lock
      ../Makefile
      ../assets
      ../crates
      ../data
    ];
  };
  cargoLock.lockFile = ../Cargo.lock;
  buildInputs = [ linux-pam ];

  # The other one is for `make run`.
  cargoBuildFlags = [
    "--workspace"
    "--exclude=oneros-nested"
  ];

  # They need a display and fonts; `make check` runs them.
  doCheck = false;

  installPhase = ''
    runHook preInstall
    make install PREFIX=$out XSESSIONS=$out/share/xsessions \
      BUILT=target/${stdenv.hostPlatform.rust.cargoShortTarget}/release
    runHook postInstall
  '';

  passthru.providedSessions = [ "oneros" ];

  meta = {
    description = "Lightweight desktop environment for low-end and legacy hardware";
    license = lib.licenses.gpl3Only;
    platforms = lib.platforms.linux;
    mainProgram = "oneros-start";
  };
}
