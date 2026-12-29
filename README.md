# idwtWM (`idwt`)

**idwt** is a minimal, scrollable-tiling Wayland window manager forked from [niri](https://github.com/niri-wm/niri). It pairs a **vertical scrolling layout** inside **horizontal workspaces** with a **sandboxed Lua 5.4** configuration engine.

> [النسخة العربية بالأسفل ↓](#idwtwm-idwt---النسخة-العربية)

## What Does `idwt` Stand For?

**`idwt`** stands for **"I Don't Want Tiling"** — a nod to the core idea behind this window manager: giving you the keyboard-driven speed and structure of a modern Wayland compositor without forcing your windows to shrink and squish into a rigid traditional tiling grid.

## How It Works

Unlike traditional tiling window managers that shrink windows to fit a fixed grid—or upstream `niri`'s horizontal strip—`idwt` organizes your desktop around two perpendicular axes:

* **Vertical Scrolling Inside a Workspace:** Windows open in a vertical flow. A single window centers cleanly at 50% width, while additional windows stack below it without squishing existing ones. You can also merge windows side-by-side in the same row when needed.

* **Horizontal Workspaces:** Workspaces are arranged left-to-right horizontally, making switching and dragging windows between workspaces in the Overview intuitive and predictable.

* **Dynamic Overview & Switcher:** Zoom out to view all workspaces and windows at once, drag windows between rows or workspaces, or quickly cycle recent windows with `Mod+Tab` / `Alt+Tab`.

## Key Features

* **Sandboxed Lua 5.4 Configuration (`~/.config/idwt/config.lua`):** Completely replaces KDL with Lua 5.4 (`mlua` + `serde`). Supports variables, loops, modular `require(...)` files, automatic hot-reloading on save, a **16 MB memory limit**, and a **5,000,000-instruction guard** to prevent infinite loops.

* **Fully Isolated Session:** Runs cleanly alongside other Wayland compositors with its own binary (`idwt`), session wrapper (`idwt-session`), desktop entry (`idwt.desktop`), systemd user units (`idwt.service`, `idwt-shutdown.target`), portals (`idwt-portals.conf`), `$IDWT_SOCKET`, and `XDG_CURRENT_DESKTOP=idwt`.

* **Xwayland Support:** Seamless X11 application support via `xwayland-satellite`.

## Default Keybindings

| Shortcut | Action |
| :--- | :--- |
| `Mod + Return` | Open terminal (`kitty`) |
| `Mod + Space` | Open application launcher (`fuzzel`) |
| `Mod + E` | Open file manager (`xdg-open ~`) |
| `Mod + O` | Toggle Overview |
| `Mod + Q` / `Alt + F4` | Close focused window |
| `Mod + M` | Merge window into current row |
| `Mod + F` / `Mod + Shift + F` | Maximize column / Fullscreen window |
| `Mod + Tab` / `Alt + Tab` | Recent windows switcher |
| `Mod + 1..9` | Switch to workspace `1..9` |
| `Print` | Take a screenshot |
| `Mod + Shift + /` | Show hotkey overlay |
| `Mod + Shift + E` | Quit `idwt` |

## Configuration Example (`~/.config/idwt/config.lua`)

```lua
return {
    input = {
        keyboard = {
            xkb = {
                layout = "us,ara",
                options = "grp:alt_shift_toggle",
            },
        },
    },
    layout = {
        gaps = 16,
    },
    binds = {
        ["Mod+Return"] = { spawn = { "kitty" } },
        ["Mod+Space"]  = { spawn = { "fuzzel" } },
        ["Mod+E"]      = { spawn_sh = "xdg-open ~" },
        ["Mod+O"]      = { action = "toggle_overview", key_repeat = false },
        ["Mod+Q"]      = { action = "close_window" },
    },
}
```

Validate your configuration at any time with:

```sh
idwt validate
```

## Build & Install

### Prerequisites

* Rust toolchain (`cargo`, `rustc`)

* Wayland & Smithay build dependencies (e.g., `libinput`, `libxkbcommon`, `mesa`, `pango`, `cairo`, `pipewire`, `systemd`)

* Optional runtime tools: `kitty`, `fuzzel`, `xwayland-satellite`, `xdg-desktop-portal-gnome` / `xdg-desktop-portal-gtk`

### Building from Source

```sh
git clone https://github.com/zxc2077x/idwtWM.git
cd idwtWM
cargo build --release --bin idwt
```

### Installing Session Files

```sh
sudo install -Dm755 target/release/idwt /usr/local/bin/idwt
sudo install -Dm755 resources/idwt-session /usr/local/bin/idwt-session
sudo install -Dm644 resources/idwt.desktop /usr/share/wayland-sessions/idwt.desktop
sudo install -Dm644 resources/idwt-portals.conf /usr/share/xdg-desktop-portal/idwt-portals.conf
sudo install -Dm644 resources/idwt.service /etc/systemd/user/idwt.service
sudo install -Dm644 resources/idwt-shutdown.target /usr/lib/systemd/user/idwt-shutdown.target
```

Generate shell completions (example for `fish`):

```sh
mkdir -p ~/.config/fish/completions
idwt completions fish > ~/.config/fish/completions/idwt.fish
```

## Upstream Attribution & License

`idwtWM` is a fork of [**niri**](https://github.com/niri-wm/niri), originally created by **Ivan Molodetskikh (YaLTeR)** and the niri contributors.

This project is licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**, the same license as upstream `niri`. See the [`LICENSE`](./LICENSE) file for the full license text.

---

# idwtWM (`idwt`) - النسخة العربية

**idwt** هو مدير نوافذ خفيف وبسيط لبيئة **Wayland** مشتق من مشروع [niri](https://github.com/niri-wm/niri). يجمع بين **التبليط القابل للتمرير عمودياً** داخل **مساحات عمل أفقية** مع محرك إعدادات معزول يعمل بلغة **Lua 5.4**.

## ماذا يعني اختصار `idwt`؟

يرمز **`idwt`** إلى عبارة **"I Don't Want Tiling"** (*لا أريد التبليط التقليدي*) — وهي إشارة مباشرة لفلسفة هذا المشروع: منحك سرعة وتنظيم مديري النوافذ الحديثين المعتمدين على لوحة المفاتيح، دون إجبار نوافذك على التقلص والانضغاط داخل شبكة تبليط تقليدية جامدة.

## كيف يعمل مدير النوافذ؟

بخلاف مديري النوافذ التقليديين الذين يضغطون النوافذ داخل شبكة ثابتة، ينظّم `idwt` سطح المكتب وفق محورين متعامدين:

* **تمرير عمودي داخل مساحة العمل:** تفتح النوافذ بتسلسل عمودي؛ النافذة الواحدة تتوسط الشاشة بعرض 50%، وتُضاف النوافذ الجديدة أسفلها دون تقليص حجم النوافذ المفتوحة، مع إمكانية دمج النوافذ جنباً إلى جنب في نفس الصف عند الحاجة.

* **مساحات عمل أفقية:** تترتب مساحات العمل أفقياً (يميناً ويساراً)، مما يجعل التنقل وسحب النوافذ بين المساحات في وضع النظرة العامة (Overview) واضحاً وسلساً.

* **نظرة عامة ومبدّل نوافذ سريع:** يمكنك عرض جميع النوافذ والمساحات دفعة واحدة، أو التبديل السريع بين النوافذ الأخيرة عبر `Mod+Tab` أو `Alt+Tab`.

## أبرز المميزات

* **إعدادات بلغة Lua 5.4 المعزولة (`~/.config/idwt/config.lua`):** استبدال كامل لصيغة KDL بلغة Lua 5.4 مع دعم المتغيرات والحلقات وتقسيم الإعدادات عبر `require(...)` والتحديث الفوري (Hot Reload) عند الحفظ، مع حماية بحد ذاكرة **16 ميجابايت** وحد **5 ملايين تعليمة** لمنع الحلقات اللانهائية.

* **جلسة معزولة بالكامل:** يعمل بجانب مديري النوافذ الآخرين دون تعارض بفضل ملفاته المستقلة (`idwt`، `idwt-session`، `idwt.desktop`، `idwt.service`، `idwt-portals.conf`، ومقبس `$IDWT_SOCKET`، ومتغير `XDG_CURRENT_DESKTOP=idwt`).

* **دعم تطبيقات X11:** تشغيل سلس لتطبيقات X11 عبر `xwayland-satellite`.

## الاختصارات الافتراضية

| الاختصار | الوظيفة |
| :--- | :--- |
| `Mod + Return` | فتح الطرفية (`kitty`) |
| `Mod + Space` | فتح مشغّل التطبيقات (`fuzzel`) |
| `Mod + E` | فتح مدير الملفات الافتراضي (`xdg-open ~`) |
| `Mod + O` | فتح / إغلاق وضع النظرة العامة (Overview) |
| `Mod + Q` أو `Alt + F4` | إغلاق النافذة النشطة |
| `Mod + M` | دمج النافذة في الصف الحالي |
| `Mod + F` / `Mod + Shift + F` | توسيع العمود / ملء الشاشة |
| `Mod + Tab` أو `Alt + Tab` | التبديل بين النوافذ الأخيرة |
| `Mod + 1..9` | الانتقال إلى مساحة العمل `1..9` |
| `Print` | التقاط لقطة شاشة |
| `Mod + Shift + /` | عرض نافذة الاختصارات |
| `Mod + Shift + E` | الخروج من جلسة `idwt` |

## البناء والتثبيت

```sh
git clone https://github.com/zxc2077x/idwtWM.git
cd idwtWM
cargo build --release --bin idwt

sudo install -Dm755 target/release/idwt /usr/local/bin/idwt
sudo install -Dm755 resources/idwt-session /usr/local/bin/idwt-session
sudo install -Dm644 resources/idwt.desktop /usr/share/wayland-sessions/idwt.desktop
sudo install -Dm644 resources/idwt-portals.conf /usr/share/xdg-desktop-portal/idwt-portals.conf
sudo install -Dm644 resources/idwt.service /etc/systemd/user/idwt.service
sudo install -Dm644 resources/idwt-shutdown.target /usr/lib/systemd/user/idwt-shutdown.target
```

يمكنك التحقق من صحة ملف إعداداتك في أي وقت عبر الأمر:

```sh
idwt validate
```

## الإسناد للمشروع الأصلي والرخصة

مشروع `idwtWM` مشتق (Fork) من مشروع [**niri**](https://github.com/niri-wm/niri) الذي أنشأه **Ivan Molodetskikh (YaLTeR)** والمساهمون في المشروع.

يخضع هذا المشروع لرخصة **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)** — وهي نفس رخصة المشروع الأصلي `niri`. يمكنك مراجعة النص الكامل للرخصة في ملف [`LICENSE`](./LICENSE).