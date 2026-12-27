<h1 align="center"><img alt="idwt" src="resources/idwt-logo.png" width="300"></h1>
<p align="center">A vertical scrollable-tiling Wayland compositor, forked from <a href="https://github.com/niri-wm/niri">niri</a>.</p>
<p align="center">
    <a href="LICENSE"><img alt="License" src="https://img.shields.io/github/license/niri-wm/niri"></a>
</p>

## About

`idwt` (*i don't want tiling*) is a cozy fork of [niri](https://github.com/niri-wm/niri) that flips the axes, swaps KDL for sandboxed Lua 5.4, and keeps its own binary, config paths, IPC socket, and session so it can happily live side-by-side with niri.

Windows line up in comfy rows along an endless strip scrolling down — opening a new window never squishes or resizes the ones you already have.

Every monitor gets its own little window strip, so nothing ever spills over onto another screen.

Workspaces are dynamic and sit side-by-side horizontally.
Each monitor has its own set, with a fresh empty workspace always waiting at the end.

Unplug a monitor and its workspaces hop over to another one; plug it back in and they scurry right back home.

## Features

- Vertical scrollable tiling with row culling (overview zoom aware)
- Horizontal [dynamic workspaces](https://niri-wm.github.io/niri/Workspaces.html)
- Unified directional navigation and animated 2-window row merge (with `Alt+F` full-row expand)
- Flipped touchpad swipe and overview scroll axes
- `Super+Tab` and `Alt+Tab` bound to the recent-windows switcher
- Sandboxed Lua 5.4 configuration (`default-config.lua`) with tracked `require` and live reloading
- Isolated `idwt` binary, CLI, completions, config paths, IPC socket, `XDG_CURRENT_DESKTOP`, systemd session, desktop entry, and portals config
- An [Overview](https://github.com/user-attachments/assets/379a5d1f-acdb-4c11-b36c-e85fd91f0995) that zooms out workspaces and windows
- Built-in screenshot UI
- Monitor and window screencasting through xdg-desktop-portal-gnome
    - You can [block out](https://niri-wm.github.io/niri/Configuration%3A-Window-Rules.html#block-out-from) sensitive windows from screencasts
    - [Dynamic cast target](https://niri-wm.github.io/niri/Screencasting.html#dynamic-screencast-target) that can change what it shows on the go
- [Touchpad](https://github.com/niri-wm/niri/assets/1794388/946a910e-9bec-4cd1-a923-4a9421707515) and [mouse](https://github.com/niri-wm/niri/assets/1794388/8464e65d-4bf2-44fa-8c8e-5883355bd000) gestures
- Group windows into [tabs](https://niri-wm.github.io/niri/Tabs.html)
- Configurable layout: gaps, borders, struts, window sizes
- [Gradient borders](https://niri-wm.github.io/niri/Configuration%3A-Layout.html#gradients) with Oklab and Oklch support
- [Background blur](https://niri-wm.github.io/niri/Window-Effects.html) for windows and layer-shell surfaces
- [Animations](https://github.com/niri-wm/niri/assets/1794388/ce178da2-af9e-4c51-876f-8709c241d95e) with support for [custom shaders](https://github.com/niri-wm/niri/assets/1794388/27a238d6-0a22-4692-b794-30dc7a626fad)
- Works with [screen readers](https://niri-wm.github.io/niri/Accessibility.html)

## Contributing

If you'd like to help with niri, there are plenty of both coding- and non-coding-related ways to do so.
See [CONTRIBUTING.md](https://github.com/niri-wm/niri/blob/main/CONTRIBUTING.md) for an overview.
