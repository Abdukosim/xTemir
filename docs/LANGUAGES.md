# Interface languages

English (the default), Uzbek (Oʻzbekcha) and Russian (Русский) are built in. Choose the language under **Options > General > Language and startup**; it changes at once.

## Language files

A language is one text file in the `lang` folder next to your sessions file (the exact folder is shown under Language, with a **Copy path** button). The file name is the language code: `uz.toml`, `tr.toml`, ...

```toml
name = "Türkçe"           # shown in the list

[strings]
"Cancel" = "İptal"
"Save"   = "Kaydet"
```

The left side is the English text of the program, exactly as it is shown; the right side is the translation. A text without a translation stays English, so a file may be partial.

Braces (`{}`, `{n}`) stand for a value that xTemir fills in, such as a name or a number. Keep them as they are; they may move to another place in the sentence:

```toml
"Imported {n} session(s) from {}." = "{} → {n}"
```

## Add a language

1. Press **New language file**. xTemir writes `lang/new.toml` with every text that can be translated, each with an empty translation.
2. Fill in the translations after the `=` signs, set `name`, and rename the file to a short code (for example `tr.toml`).
3. Choose the language in the list, or press **Reload language** after editing.

A file named like a built-in language (`uz.toml`, `ru.toml`) adds to it and wins over the built-in text, so you can correct a translation without a new build.

## For developers

- Wrap every text of the window in `crate::lang::tr("English text")`, and finished messages that already contain values in `crate::lang::msg(&text)`.
- Add the text to both `lang/uz.toml` and `lang/ru.toml`. A test checks that the two files have the same keys and the same `{values}`.
