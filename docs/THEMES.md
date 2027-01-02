# Color themes

A theme is one TOML file. It colors the interface, the terminal, or both. All of them are listed under **Options > Window > Themes**, where each one can be applied, exported, duplicated and imported. Your own themes can also be renamed and deleted; the built-in ones stay.

## Your own theme

Themes of your own live in the `themes` folder next to your sessions file (the page shows the path and has a **Copy path** button). The quickest start:

1. Press **Duplicate** on the theme closest to what you want.
2. Open the new file in any editor and change the colors.
3. Press **Reload themes**.

**Import theme…** takes a file someone else exported. If its name is taken, it gets a number.

## File format

```toml
name = "My Monokai"          # shown in the list; must not repeat another name
background = "#272822"
foreground = "#f8f8f2"
cursor     = "#f8f8f0"        # optional (default: foreground)
selection  = "#49483e"        # optional
# 16 colors: black, red, green, yellow, blue, magenta, cyan, white,
# then the same eight in their bright form.
ansi = [
  "#272822", "#f92672", "#a6e22e", "#f4bf75",
  "#66d9ef", "#ae81ff", "#a1efe4", "#f8f8f2",
  "#75715e", "#f92672", "#a6e22e", "#f4bf75",
  "#66d9ef", "#ae81ff", "#a1efe4", "#f9f8f5",
]
```

Colors are written `#rrggbb`. A file with a mistake is skipped, and **Reload themes** names the file and the problem. Themes are read when xTemir starts and when you press Reload.

## Interface colors

An `[interface]` section makes the theme appear in the **Theme** list. The built-in files in [`assets/themes`](../assets/themes) are full examples.

```toml
name = "My Light"

[interface]
panel = "#f6f8fa"
window = "#ffffff"
sunken = "#ffffff"
faint = "#f6f8fa"
text = "#1f2328"
weak_text = "#59636e"
line = "#d0d7de"
button = "#f6f8fa"
button_hover = "#eaeef2"
accent = "#0969da"
# ok, warn, error and info are optional.
```

The terminal colors can be in the same file under `[terminal]`, with the keys shown above. A theme with both switches the terminal colors when you pick it.
