{
  description = "hyprcursorblur: motion blur for the mouse cursor in Hyprland (Rust engine, C++ plugin shim)";

  inputs = {
    nixpkgs = {
      url = "github:nixos/nixpkgs/nixos-unstable";
    };
  };

  outputs =
    { nixpkgs, ... }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      # Built with this flake's nixpkgs: only matches your Hyprland if nixpkgs follows yours. Prefer the overlay or module.
      packages = forAllSystems (pkgs: {
        default = pkgs.callPackage ./package.nix { };
      });

      # Adds pkgs.hyprlandPlugins.hyprcursorblur, built against your own pkgs.hyprland.
      overlays = {
        default = final: prev: {
          hyprlandPlugins = prev.hyprlandPlugins // {
            hyprcursorblur = final.callPackage ./package.nix { };
          };
        };
      };

      homeManagerModules = {
        default = ./hm-module.nix;
        hyprcursorblur = ./hm-module.nix;
      };

      devShells = forAllSystems (pkgs: {
        default = pkgs.mkShell {
          inputsFrom = [ (pkgs.callPackage ./package.nix { }) ];
          packages = with pkgs; [
            clippy
            rustfmt
          ];
        };
      });

      formatter = forAllSystems (pkgs: pkgs.nixfmt-tree);
    };
}
