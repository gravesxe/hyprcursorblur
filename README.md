# hyprcursorblur

A live motion blur for the mouse cursor in [Hyprland](https://hypr.land), like macOS. When you move the pointer
quickly, it leaves a short, fading trail of copies of itself. Slow movements stay sharp.

This is a Hyprland port of [CursorMotionBlur](https://github.com/sidlikesgrapess/CursorMotionBlur) by sidlikesgrapess,
a Windows tray app. The blur logic is a direct port of its engine, rewritten in Rust.

<video src="demo.webm" controls muted loop width="100%">
  <a href="demo.webm">Watch the demo</a>
</video>

## Requirements

- **Hyprland 0.57** with the **Lua config** (`hyprland.lua`). The legacy hyprlang config is untested.
- Plugins must be built against the exact Hyprland you run. Rebuild after every Hyprland update. A mismatched build
  refuses to load and shows a notification instead.
- Works alongside [hypr-dynamic-cursors](https://github.com/VirtCode/hypr-dynamic-cursors). hyprcursorblur hooks no
  functions, so the two never patch the same code.

## Install

### NixOS / Home Manager (recommended)

Add the flake input:

```nix
# flake.nix
inputs = {
  hyprcursorblur = {
    url = "github:gravesxe/hyprcursorblur";
    inputs = {
      nixpkgs = {
        follows = "nixpkgs";
      };
    };
  };
};
```

Then pick **one** of these:

**a) Home Manager module.** It adds the plugin and writes its settings for you:

```nix
{ inputs, ... }:
{
  imports = [ inputs.hyprcursorblur.homeManagerModules.default ];

  programs = {
    hyprcursorblur = {
      enable = true;
      toggleBind = "CTRL + ALT + B"; # optional
      settings = {
        opacity = 50;
        minSpeed = 29;
        trailMs = 25;
        pauseFullscreen = true;
      };
    };
  };
}
```

It requires `wayland.windowManager.hyprland.enable = true` and `configType = "lua"`. The plugin is built with
`pkgs.callPackage`, so it always matches the `pkgs.hyprland` you run. If your Hyprland comes from the Hyprland flake
instead, set `programs.hyprcursorblur.package` to a build against that one.

**b) Overlay.** Use this if you write your Lua config yourself:

```nix
nixpkgs = {
  overlays = [ inputs.hyprcursorblur.overlays.default ];
};

wayland = {
  windowManager = {
    hyprland = {
      plugins = [ pkgs.hyprlandPlugins.hyprcursorblur ];
    };
  };
};
```

Then configure it in Lua as shown under [Configuration](#configuration).

**c) Source only.** Use `flake = false` on the input, then:
`pkgs.callPackage "${inputs.hyprcursorblur}/package.nix" { }`.

Without Home Manager, load `"${pkg}/lib/libhyprcursorblur.so"` with `hl.plugin.load(...)` in your config.

### Other distros

You need: the Hyprland headers for your running version, `pkg-config`, a C++26 compiler (GCC 14+), Lua headers, and Rust
(`cargo`, `rustc`). The Rust part has no crate dependencies, so the build never downloads anything.

**With hyprpm:**

```sh
hyprpm update
hyprpm add https://github.com/gravesxe/hyprcursorblur
hyprpm enable cursorblur
```

Then add `hl.exec_cmd("hyprpm reload -n")` to your startup, as described in the
[Hyprland plugin docs](https://wiki.hypr.land/Plugins/Using-Plugins/).

**By hand:**

```sh
git clone https://github.com/gravesxe/hyprcursorblur
cd hyprcursorblur
make            # builds out/cursorblur.so
make load       # loads it into the running session (make unload removes it)
```

To load it at every start, add to `hyprland.lua`:

```lua
hl.plugin.load("/path/to/hyprcursorblur/out/cursorblur.so")
```

## Configuration

```lua
hl.config({
    plugin = {
        cursorblur = {
            enabled = true,
            opacity = 50,            -- how solid the blur is right behind the pointer (1-100 %)
            min_speed = 29,          -- no blur below this speed, in cm/s on the main monitor (0-100, 0 = always blur)
            trail_ms = 25,           -- how far back in time the blur reaches (10-150 ms)
            pause_fullscreen = true, -- no blur on a monitor showing a fullscreen window
        }
    }
})

-- switch it on and off (until the config is next reloaded)
hl.bind("CTRL + ALT + B", hl.plugin.cursorblur.dsp_toggle())
```

The main monitor is the one at position `0x0`. Its physical size, from EDID, turns cm/s into pixels; if it reports no
sensible size, the plugin assumes 96 dpi.

To try values live: `hyprctl keyword plugin:cursorblur:trail_ms 60`. To toggle from a script:
`hyprctl dispatch 'hl.plugin.cursorblur.dsp_toggle()'`.

## Differences from the Windows original

- **No lag, and it shows above everything.** The original draws on an overlay window, so its blur trails a frame or two
  behind the pointer and can't appear over the Start menu or notifications. Here the blur is drawn in the compositor's
  own frame, above every window, bar and notification, and under the cursor.
- **No "hide the real cursor when fast".** It existed to cover up that lag, which doesn't exist here.
- **No tray icon, settings window, hotkey or autostart.** Your Hyprland config replaces them.

## How it works

The blur engine lives in Rust (`core/`). Hyprland plugins talk to the compositor through C++ classes, so a small C++ shim
(`shim/`) connects the two:

- `core/src/lib.rs`: records the pointer path and only blurs above the minimum speed. It changes state only after the
  speed has stayed past the line for 16 ms, and stops below half of it. It lays out the copies along the path, fading
  with age. Their opacity is set so the overlapping copies add up to the target opacity however densely they are spaced.
- `core/src/ffi.rs`: the C ABI. Every entry point catches panics, so the engine can never take the compositor down.
- `shim/main.cpp`: plugin entry points, config values, pointer and render events, the toggle dispatcher.
- `shim/BlurPassElement.*`: draws the copies with Hyprland's renderer.

The blur is added at the last render stage. With a hardware cursor it simply sits under the cursor plane. With a
software cursor (some drivers, or plugins that transform the cursor) the shim inserts it just below the cursor's
element. While the trail fades after the mouse stops, the plugin damages only the area it covers. While the mouse is
still it causes no extra frames; a frame drawn for something else costs it one quick check.

## Development

```sh
nix develop     # or install the tools listed above
make check      # engine unit tests
make
```

## License

Public domain ([Unlicense](LICENSE)), like the original. Credit for the blur design goes to
[sidlikesgrapess](https://github.com/sidlikesgrapess/CursorMotionBlur).
