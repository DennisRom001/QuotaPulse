# Provider logos

Drop the official logo of each provider here. Nothing else to change: the app
picks the files up at build time (`src/components/providers/ProviderLogo.tsx`)
and shows them everywhere, centred in a fixed square with `object-fit: contain`.

| Provider | File name |
|---|---|
| Claude | `claude` |
| ChatGPT / Codex | `chatgpt` |
| Gemini | `gemini` |
| Cursor | `cursor` |
| LiteLLM | `litellm` |

- Format: `.svg` (best), `.png` or `.webp`, transparent background, at least
  64 × 64 px for bitmaps, cropped with no margin.
- Optional `<name>-dark.<ext>`: the version for dark surfaces (dark theme and
  the floating capsule). Add it when the logo is black, e.g. `chatgpt-dark.svg`.

Until a file exists, that provider keeps its previous line icon.
