# Build with the same nixpkgs as the running Hyprland, so the plugin matches its ABI:
#   pkgs.callPackage "${inputs.hyprcursorblur}/package.nix" { }
{
  lib,
  hyprlandPlugins,
  cargo,
  rustc,
}:
hyprlandPlugins.mkHyprlandPlugin {
  pluginName = "hyprcursorblur";
  version = "0.1.0";

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Makefile
      ./core/Cargo.toml
      ./core/Cargo.lock
      ./core/src
      ./shim
    ];
  };

  nativeBuildInputs = [
    cargo
    rustc
  ];

  dontUseCmakeConfigure = true;

  # no crates to fetch: the engine has no dependencies
  preBuild = ''
    export CARGO_HOME="$TMPDIR/cargo"
  '';

  doCheck = true;
  checkTarget = "check";

  installPhase = ''
    runHook preInstall
    install -Dm755 out/cursorblur.so $out/lib/libhyprcursorblur.so
    runHook postInstall
  '';

  meta = {
    description = "Motion blur for the mouse cursor in Hyprland (port of CursorMotionBlur)";
    license = lib.licenses.unlicense;
    platforms = lib.platforms.linux;
  };
}
