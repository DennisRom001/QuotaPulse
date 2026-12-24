---
name: LumeQuota
description: Monitor de cuotas de IA de escritorio — ecosistema Lume, compacto y honesto
colors:
  ground: "#ECEEE9"
  card: "#FAF9F5"
  inset: "#FFFFFF"
  rail: "#E1E4DD"
  hairline: "#DCE0D8"
  text: "#1F2933"
  text-secondary: "#52606D"
  text-muted: "#5C6975"
  accent: "#3DDC84"
  on-accent: "#0F291E"
  accent-text: "#14703F"
  chart-line: "#1F9D5A"
  estimate: "#A3ACA4"
  warn: "#945400"
  warn-fill: "#D98E24"
  danger: "#B42318"
  notice: "#FBF1DC"
  notice-border: "#D99A38"
  notice-text: "#6E4B10"
  ground-dark: "#121417"
  card-dark: "#1E2128"
  inset-dark: "#252932"
  rail-dark: "#2D323C"
  hairline-dark: "#2D323C"
  text-dark: "#F1F5F9"
  text-secondary-dark: "#94A3B8"
  text-muted-dark: "#8C9BB0"
  warn-dark: "#E0A040"
  danger-dark: "#F07164"
  notice-dark: "#262016"
  notice-border-dark: "#C58A2B"
  notice-text-dark: "#EADFC9"
typography:
  figure: { fontFamily: "JetBrains Mono, Cascadia Mono, monospace", fontSize: "22px", fontWeight: 600, fontFeature: "\"tnum\" 1" }
  percent: { fontFamily: "JetBrains Mono, Cascadia Mono, monospace", fontSize: "15px", fontWeight: 600, fontFeature: "\"tnum\" 1" }
  title: { fontFamily: "Plus Jakarta Sans, Segoe UI Variable, sans-serif", fontSize: "13px", fontWeight: 600, letterSpacing: "-0.01em" }
  body: { fontFamily: "Plus Jakarta Sans, Segoe UI Variable, sans-serif", fontSize: "11.5px", fontWeight: 500, lineHeight: 1.45 }
  label: { fontFamily: "Plus Jakarta Sans, Segoe UI Variable, sans-serif", fontSize: "10.5px", fontWeight: 500 }
  status: { fontFamily: "Plus Jakarta Sans, Segoe UI Variable, sans-serif", fontSize: "9.5px", fontWeight: 600, letterSpacing: "0.05em" }
rounded:
  window: "10px"
  card: "14px"
  dock: "12px"
  control: "9px"
  pill: "999px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  card: "14px"
---

# Design System: LumeQuota

## Overview

LumeQuota belongs to the Lume family (LumeNotes, Lume Pad). Two themes share one layout and one accent: **Tactile Workspace** (light, soft stone and warm white cards) and **Bento Studio** (dark, deep graphite and slate cards). The setting offers Light, Dark and System.

It is a tray widget first: everything reads at 360 px wide, and a wider window gains columns, not bigger type. No glass, glow or gradient, and never a bar or percentage without a real figure behind it.

Tokens live in `src/styles/design-system.css` as `--qp-*` variables (the prefix predates the name).

## Colors

- **Accent** #3DDC84: the active dock item, the selected range, switches that are on, progress fills and live dots. Text and icons on it are always On Accent #0F291E.
- **Accent as text**: #14703F in light (the accent itself is unreadable on a light card), #3DDC84 in dark. Thin chart lines use #1F9D5A in light.
- **Warn / Danger**: a bar turns ochre from 70 % and red from 90 %. In light, ochre has a darker tone for text (#945400) and a brighter one for bars and dots (#D98E24).
- **Estimate** grey: estimated bars (Cursor), always with `~` before the number.
- **Notice**: the amber box for a provider with no session. Dashed border in light, solid in dark, with a neutral high-contrast button.

### Named Rules
**The One Headline Rule.** At most one headline card per view, with the live window closest to its limit. With no live figure it says so in words.

**The Accent Is Status Rule.** Green means active or live. Providers are never colour-coded.

## Typography

**Interface:** Plus Jakarta Sans. **Figures and code:** JetBrains Mono with `tabular-nums`. Both are variable fonts bundled in `public/fonts/` (SIL OFL); nothing is fetched at run time.

Figures inside a sentence ("Se reinicia en 3d 0h") and backticked commands go through `components/text/Figures.tsx`, which sets only those parts in mono. Nothing but figures goes above 13 px.

## Layout

A single vertical column inside a resizable window (minimum 360 × 420 px). Top to bottom: header bar (brand mark, quick actions, window controls), the dock, the range selector, the headline card, then provider cards. Window gutter 12 px at 360 px, 16 px from 640 px; card padding 14 px; gap between cards 10 px.

Responsive behaviour adds columns, not size: 1 column below 640 px, 2 from 640 px, 4 from 1320 px. Settings and Compare go to two columns from 900 px.

**360 px rules:** no horizontal overflow, ever (`min-width: 0` on every flex/grid child that holds text). Long labels truncate with an ellipsis and a `title` tooltip, never by clipping mid-glyph. Numbers never wrap or truncate: the label beside them gives way first. Segmented controls that do not fit scroll horizontally inside their own track, never the page.

**Widget mode:** a fixed 360 × 274 window made of a compact headline card (most constrained live figure, no caption row) and one card listing a row per provider: icon, name, 4 px bar, window code (5H, DÍA, MES) and percentage. The same honesty applies: a provider without a live figure shows its status word instead of a bar. Everything fits without scrolling.

**Compare at tray width:** below 480 px the provider gauge is hidden so figures never truncate. Gauges draw no ring at all when there is no real figure.

## Elevation & Shapes

Flat by default: a value step plus a 1 px hairline. Light cards add `0 1px 2px rgb(31 41 51 / 0.05)`; dark uses the hairline alone. The OS window is transparent and the page paints a solid ground across it.

Window 10 px, cards 14 px, dock 12 px, controls and notices 9 px; pills, chips, bars and dots fully rounded.

## Iconography

- **App logo:** `docs/brand/LumeQuota.png`. Its slate half disappears on dark, so in the dark header, the tray and the app icon it sits on a light tile (#FAF9F5). Never redraw or recolour it.
- **Provider logos:** the official files in `src/assets/providers/` (see its README), always in a square slot, centred, `object-fit: contain`. A provider without a file keeps its earlier line icon.
- **Tray badges:** `public/providers/*.png`, embedded by `src-tauri/src/tray_badges.rs`.
- **Interface icons:** one custom SVG set on a 16 px grid, 1.5 px stroke, `currentColor`. No icon library.

## Components

- **Dock:** one segmented bar (12 px radius, card surface, hairline). The active item is an accent pill. Provider icons carry a health dot.
- **Range selector:** a compact floating pill, right-aligned with the cards; the selected range is filled with the accent.
- **Headline card:** caption and EN VIVO pill, provider and figure, 6 px bar, window name and reset time.
- **Provider card:** icon, name and percentage, plan on the right; window and reset; 5 px bar; status dot and label at the bottom. With no real figure, a one-line note replaces the bar.
- **Notice + action:** amber box with a neutral pill button.
- **Buttons:** primary is dark slate in light and near-white in dark; quiet is a card-coloured pill with a hairline.
- **Floating capsule:** a graphite pill in both themes, 34 px tall: one icon per provider with a status dot, and a 2 px bar only when there is a real figure.

## Don'ts

- **Don't** show a bar, a 0 % or a computed percentage when no real figure exists.
- **Don't** write accent-coloured text on a light surface, or white text on the accent.
- **Don't** use gradients, glows, glass or shadows larger than 2 px on cards.
- **Don't** colour-code providers.
- **Don't** let any element cause horizontal page scroll at 360 px.
