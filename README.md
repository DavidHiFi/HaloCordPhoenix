# HaloCord community themes

[Download all 56 themes and the offline editor](https://github.com/DavidHiFi/HaloCordPhoenix/archive/refs/heads/community-themes.zip) · [Contribute a palette](CONTRIBUTING.md) · [HaloCord client](https://github.com/DavidHiFi/HaloCordPhoenix/tree/main)

This is a standalone theme pack for HaloCord Phoenix builds with the **Themes** tab. It contains colour files and a local editor. It doesn't install a client, select a build channel or change Discord on its own.

## Use a theme

1. Extract the ZIP. In HaloCord open **Themes → + File**.
2. Pick one file from **themes** and switch it on. Only one theme is active at a time.
3. To try another, import and select it. To go back, switch the current theme off or select your previous one.

To try just Nord, choose **+ URL** and paste this link.

```text
https://raw.githubusercontent.com/DavidHiFi/HaloCordPhoenix/community-themes/themes/hc-nord.theme.css
```

Importing the same filename updates that copy. Keep the previous file somewhere else if you want to undo the update. **Open Folder** lets you copy files yourself. Choose **Reload** after changing files there. Turn off a theme before deleting it. Deleting it from HaloCord also removes its saved options. Quick CSS can override palette colours, so switch it off temporarily to compare a theme with the preview.

**An old theme comes back after restart** · Open the **Desktop Themes** plugin settings and set its **Theme** dropdown to **Off**. Leave the plugin enabled so you can still see the Themes tab. Pick your theme in the tab again. The dropdown can otherwise reapply its own file each time Discord starts.

## Make your own

Open **HaloCord Themes.html** in a browser after extracting the pack. It works offline. Pick a starting palette, choose any of the eight colour swatches and give your copy a name. **Reset palette** discards edits. **Save theme** downloads a single file. Use the saved theme section to reopen a studio file or preview a palette from a submission. Save before changing the starting palette or closing the page.

The preview illustrates the colours. Discord controls, plugins and user overrides can change the final appearance. The editor checks all 16 foreground and surface pairs for a minimum contrast of 4.5 to 1. It blocks export and submissions if a pair fails. The theme files use fixed colour values with no scripts, fonts, animation, remote assets or background polling.

**Submit on GitHub** opens a draft containing the palette name and colours. The link sends those values to GitHub when opened. Nothing is posted until you submit the issue. Contributions go through review and checks. Existing installations never update from submissions automatically.

## Included palettes

- **Originals** · HaloCord Original (green on near-black) and MochaCord Original (blue on Mocha). These use the historic HaloUI colours, with opaque surfaces for the desktop theme format.
- **HaloCord** · Halo Blue, Halo OLED, Halo Paper, Wattle, Coral Coast and Ember
- **Catppuccin** · Latte, Frappe, Macchiato and Mocha, plus Latte Soft Lavender and Flamingo, Frappe Soft Green and Blue, Macchiato Deep Pink and Blue, and Mocha Deep Flamingo and Green
- **Editor palettes** · Ayu Mirage, Ayu Light, Material Ocean, Night Owl, SynthWave 84, GitHub Dark and Light, Oxocarbon Dark and Light, Palenight, Cobalt2 and Zenburn
- **Community styles** · Aero Glass, Chrome Pop, Vaporwave Dusk, Matcha Cream, Sakura Milk, Lamplit Library, Acid Circuit, Velvet Mourning, Cottage Linen and Arcade Afterglow
- **Light and dark pairs** · Tokyo Day and Tokyo Night, Gruvbox Light and Dark, Rose Pine Dawn and Rose Pine, Solarized Light and Dark
- **Dark** · Dracula, Nord, Everforest, One Dark, Monokai and Kanagawa Wave

The named palettes are independent adaptations of colour schemes associated with [Dracula](https://draculatheme.com/), [Nord](https://www.nordtheme.com/), [Tokyo Night](https://github.com/folke/tokyonight.nvim), [Gruvbox](https://github.com/morhetz/gruvbox), [Catppuccin](https://catppuccin.com/), [Rosé Pine](https://rosepinetheme.com/), [Solarized](https://ethanschoonover.com/solarized/), [Everforest](https://github.com/sainnhe/everforest), [One Dark](https://github.com/atom/one-dark-syntax), [Monokai](https://monokai.pro/) and [Kanagawa](https://github.com/rebelot/kanagawa.nvim). Some colours have been adjusted for readability. These ports are unaffiliated with their namesakes.

## Verification and licence

The editor uses the [original MochaCord role map](https://github.com/DavidHiFi/HaloCord-Discord-Phoenix/blob/main/themes/MochaCord.theme.css) for desktop controls, surfaces and status colours. Earlier 1.0.0 studio files can still be opened. If a plugin such as Mocha Look reapplies its colours at startup, turn off that override before choosing a different theme.

[Theme checks](https://github.com/DavidHiFi/HaloCordPhoenix/actions/workflows/theme-pack.yml?query=branch%3Acommunity-themes) compare generated files against the source and exercise the reference client's parser in a temporary profile. See [the contributor guide](CONTRIBUTING.md) for the scope and local commands.

The pack and editor use the [EUPL 1.2](LICENSE). The blue HaloCord icon comes from the [HaloCord project](https://github.com/DavidHiFi/HaloCord-Sunbird). Names and marks belong to their respective owners.
