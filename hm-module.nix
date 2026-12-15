# Home Manager module: adds the plugin to wayland.windowManager.hyprland (Lua config) and writes its settings.
# The package is built from your own pkgs, so it always matches the Hyprland you run.
{
  config,
  lib,
  pkgs,
  ...
}:
let
  cfg = config.programs.hyprcursorblur;
  hyprland = config.wayland.windowManager.hyprland;
in
{
  options = {
    programs = {
      hyprcursorblur = {
        enable = lib.mkEnableOption "hyprcursorblur, motion blur for the Hyprland mouse cursor";

        package = lib.mkOption {
          type = lib.types.package;
          default = pkgs.callPackage ./package.nix { };
          defaultText = lib.literalExpression ''pkgs.callPackage "''${hyprcursorblur}/package.nix" { }'';
          description = ''
            The plugin package. The default is built against `pkgs.hyprland`; if Hyprland comes from somewhere else (such
            as the Hyprland flake), build it with that: `callPackage ./package.nix { hyprlandPlugins = ...; }`.
          '';
        };

        settings = {
          opacity = lib.mkOption {
            type = lib.types.ints.between 1 100;
            default = 50;
            description = "How solid the blur is right behind the pointer, in %.";
          };
          minSpeed = lib.mkOption {
            type = lib.types.ints.between 0 100;
            default = 29;
            description = "No blur below this pointer speed, in cm/s on the main monitor (0: always blur).";
          };
          trailMs = lib.mkOption {
            type = lib.types.ints.between 10 150;
            default = 25;
            description = "How far back in time the blur reaches, in ms.";
          };
          pauseFullscreen = lib.mkOption {
            type = lib.types.bool;
            default = true;
            description = "No blur on a monitor showing a fullscreen window.";
          };
        };

        toggleBind = lib.mkOption {
          type = lib.types.nullOr lib.types.str;
          default = null;
          example = "CTRL + ALT + B";
          description = "Keys that switch the blur on and off (until the config is next reloaded). Null: no bind.";
        };
      };
    };
  };

  config = lib.mkIf cfg.enable {
    assertions = [
      {
        assertion = hyprland.enable;
        message = "programs.hyprcursorblur needs wayland.windowManager.hyprland.enable.";
      }
      {
        assertion = (hyprland.configType or "lua") == "lua";
        message = "programs.hyprcursorblur supports only the Lua config (wayland.windowManager.hyprland.configType = \"lua\").";
      }
    ];

    wayland = {
      windowManager = {
        hyprland = {
          plugins = [ cfg.package ];
          settings = {
            # renders as hl.config({ plugin = { cursorblur = { ... } } })
            config = {
              plugin = {
                cursorblur = {
                  enabled = true;
                  opacity = cfg.settings.opacity;
                  min_speed = cfg.settings.minSpeed;
                  trail_ms = cfg.settings.trailMs;
                  pause_fullscreen = cfg.settings.pauseFullscreen;
                };
              };
            };
            bind = lib.mkIf (cfg.toggleBind != null) [
              {
                _args = [
                  cfg.toggleBind
                  (lib.generators.mkLuaInline "hl.plugin.cursorblur.dsp_toggle()")
                ];
              }
            ];
          };
        };
      };
    };
  };
}
