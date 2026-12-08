# Language configurations

`language-configuration.json` files of VS Code's built-in language extensions (`extensions/*/`), copied
unchanged from the commit pinned in `tools/vscode-oracle/VSCODE_COMMIT`. MIT License, Copyright (c) Microsoft
Corporation. They tell the editor (`hutaca_text::Editor`) which brackets and quotes close, how Enter indents and
what a comment is: `Language::editor_config` in `src/lang.rs` picks one per language.

TOML and plain text have none: the editor uses VS Code's configuration for plain text.
