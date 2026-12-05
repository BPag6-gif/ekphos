# Changelog

Notable Ekphos changes are summarized here. The in-app “What’s new” dialog shows the entry that matches the installed version.

## [Unreleased]

- File tree and text colours in the style of [eilmeldung](https://github.com/christo-auer/eilmeldung) (its look only; the code is written independently). The selected tree row is one full-width bar in the row's own accent colour with the text knocked out of it (softer, and not bold, while the file tree is not the focused pane); hovering a row washes it faintly with the same accent; rows read `▶ ` / `▼ ` markers for folders and two blanks for notes (so a note's icon sits under its folder's icon, with no guide lines), folders in the secondary accent and notes in the primary one, an italic dimmed entry count after each folder name and the open note in bold. The Nerd Font icons and the toolbar row are unchanged, and the keyboard on the toolbar still hides the list selection. The theme's colour roles are shared the way eilmeldung shares its palette, from each theme's own colours: one primary accent for all heading levels, links, list markers, frontmatter and the status bar brand, the secondary accent for folders, the info accent for tags, the foreground for reading text, emphasis and code, and the muted colour for quotes, separators and the status bar's mode and statistics. Backgrounds, selection, line highlights, annotation highlights and the pane focus tint keep their own colours and precedence. A new bundled theme, `eilmeldung`, uses fixed stand-ins for that app's default terminal colours. `tree_style = "eilmeldung"` (the default) or `"classic"` under `[ui]` picks the look; `classic` restores the old tree and each theme's per-role colours exactly.
- Document tabs: several documents can now be open at once, one tab each, in a bar above the content pane. The look is after the buffer line of barbar.nvim by romgrk, the author of kui.nvim (kui.nvim itself only draws pixel widgets and has no tabs; the tab look in its demo is barbar's, plus kitty's own powerline tab bar): each tab is a rounded pill with the document's icon, its name (with its folder in front when two tabs share a name), and at the right a close button (on the active tab and under the pointer), a dot while the document has unsaved changes, or a pin. The active tab is accent-tinted, the others dim. Tabs are ordinary text cells with Powerline half-circle ends (Nerd Font glyphs, checked against kitty's bundled Symbols Nerd Font Mono), so they are smooth, work in every terminal and need no graphics protocol. Behaviour follows VS Code's preview tabs: a single click on a file in the tree opens it in the current *preview* tab (its name is italic) and the next single click replaces it; editing the tab, double-clicking it or its file, pinning it, or opening it with a middle-click or Ctrl/Cmd-click in the tree makes it permanent, and a permanent tab is never replaced (the click opens a new preview tab instead). Opening a file that is already open focuses its tab. Every tab remembers how it was left: view or edit mode with its edit buffer and undo history, scroll position, cursor, selection, folds, a spreadsheet's cell cursors and active sheet, a canvas' camera. Works for notes, Word documents, spreadsheets, bases, canvases and designs; the outline, highlights, search, selection, big headings and images all follow the active tab. Keys (all rebindable): `g t` / `g T` or `Ctrl+PageDown` / `Ctrl+PageUp` next and previous tab (inside a spreadsheet Ctrl+PageDown / PageUp keep switching sheets; `g t` is free there), `Alt+1` to `Alt+9` or `g 1` to `g 9` go to a tab (9 is the last; Option must send Alt, see `macos_option_as_alt` in kitty), `Ctrl+W` or `g x` close, `Ctrl+Shift+T` or `g r` reopen the tab closed last (kept for 20; terminals that cannot tell Ctrl+Shift+T from Ctrl+T need `g r`), `g p` pin or unpin. In the editor the next, previous and go-to keys work; close and pin are left to the menu and the mouse because `Ctrl+W` is a text key there. Mouse: click selects, the close button or a middle-click closes (a pinned tab shows a pin you click to unpin and ignores the middle-click), dragging reorders (pinned tabs stay on the left), the wheel over the bar scrolls it, `‹` `›` appear and scroll when the tabs do not fit (scrolling goes through the same row-viewport code as the note and the editor, one column per unit; the active tab is brought into view whenever it changes), right-click offers Close, Close Others, Close to the Right, Pin / Unpin, Copy Path and Reveal in File Tree. Closing a tab with unsaved changes brings it forward and asks (Save / Discard / Keep editing); Close Others and Close to the Right leave such tabs open; the last tab is never closed; quitting asks first while any tab has unsaved changes. The menus gain File > Close Tab, Go > Next Tab, Previous Tab, Reopen Closed Tab and an Open Tabs list, and View > Pin Tab. The open tabs, their pins and the active tab are restored on the next start (`tabs.json` in the cache folder, per notes folder; files that are gone are dropped without a word). The bar is hidden in zen mode; `tabs = false` under `[ui]` removes it and every tab key and restores the single-document layout exactly.

- A menu bar across the top of the screen, `File | Edit | View | Go | Help`, after the one in sinelaw/fresh (its behaviour only; the code is written independently). Open it with `F10` (File; rebindable as `open_menu_bar`), with `Alt` plus the underlined letter (`Alt+F`, `Alt+E`, `Alt+V`, `Alt+G`, `Alt+H`) or by clicking a title. In a menu `Left` / `Right` move between menus (wrapping) and close or open submenus, `Up` / `Down` / `Home` / `End` move through the items (separators and disabled items are skipped), `Enter` or `Space` runs the item, a letter runs the item with that underlined letter, `Esc` closes one level. With the mouse, hovering another title switches menus, hovering an item highlights it and opens its submenu, a click runs it, and a click outside closes the menu without reaching what is beneath. Every item runs the same command as its key, shows that key at its right edge (read from your keymap, so rebinding updates the menu), and is dimmed when it cannot run (Save on a Word document or in the note view, Cut without a selection, editing items when nothing can be edited). Ticks mark the current mode, the shown panes and the active settings. Menus: **File** (new note / folder / design, open folder and recent folders, save, rename, move, paste, delete, settings, quit), **Edit** (undo, redo, cut, copy, paste, select all, find in note, search notes, highlight, highlight colour, comment, remove highlight), **View** (View / Edit / Live Edit, sidebar, outline, highlights list, zen mode, frontmatter, floating cursor, fold and unfold all, word wrap, editing mode, theme, options), **Go** (back, forward, next and previous note, go to heading, next and previous highlight, journal, graph, tasks) and **Help** (keyboard shortcuts, what's new, About). The bar takes one row and is hidden in zen mode; `menu_bar = false` under `[ui]` removes it and gives the row back. The menus are drawn by the same dropdown widget as the right-click menus. A dropdown is pulled back inside the screen and scrolls (wheel or keys) when it is taller than the screen. Kitty on macOS sends Option as composed characters unless `macos_option_as_alt yes` is set in `kitty.conf`; without it `Alt+F`, `Alt+V`, `Alt+G` and `Alt+H` also work as Option+F / V / G / H in the note view, and `F10` always works.

- Spreadsheets: `.xlsx`, `.xlsm`, `.xls`, `.ods`, `.csv` and `.tsv` files now appear in the file tree (with a spreadsheet icon; `~$` and `.~lock.` files are left out) and open in the note area as a read-only cell grid, after maaslalani/sheets: column letters over a row-number gutter, a cell cursor, an address-and-content bar (it shows a cell's formula when the file stores one; formulas are never calculated, the saved values are shown) and a row of sheet tabs. Numbers and dates sit against the right of their column, text against the left, columns are sized from the first 200 rows and long cells end in `…`. Only the cells on screen are drawn, and the file is read in the background, so a 100,000-row sheet opens and scrolls at once. Move with `h` `j` `k` `l` or the arrows, `gg` / `G`, `0` / `$` (or Home / End), PgUp / PgDn and Ctrl+D / Ctrl+U; `[` / `]` or Ctrl+PgUp / Ctrl+PgDn (or a click on a tab, or on a sheet in the outline pane, which lists the sheets) switch sheets; `v` or Shift+arrows or a mouse drag select a range, and `y`, Ctrl+C, the right-click menu or releasing the drag copies it as tab-separated text; `/` and Ctrl+F find a cell. The mouse wheel (Shift+wheel sideways) scrolls through the same viewport code as the note and the editor. Spreadsheets are never written (editing is refused with "Spreadsheets are read-only"); an encrypted or damaged file says so in the viewer. Rename keeps the file's own extension; spreadsheets cannot be moved.

- Word documents: `.docx` files now appear in the file tree (with a Word icon; `~$` lock files and legacy `.doc` files are left out) and open in the note view, read-only. Ekphos converts the document to Markdown in memory (it is never written back, and nothing is added next to it): headings (Title and Heading styles), bold, italic and strikethrough, bulleted and numbered lists with Word's own labels and nesting, tables (merged cells leave the spanned cells blank), hyperlinks (web and mail only), footnotes and endnotes as `[^n]`, page and section breaks as rules, text boxes, equations as LaTeX, embedded images (saved by content hash in the cache folder and shown through the usual image path; linked remote images are never fetched) and Word comments as highlights with their comment. Outline, search, selection and copy (which copies the converted Markdown) all work. Editing, the live editor, highlights, task toggling and the context-menu items that edit are refused with "Word documents are read-only", and the status bar shows "Word · read-only". A changed file is converted again when Ekphos regains focus; a corrupt, password-protected or oversized file shows "Couldn't read this Word document: …" instead. Underline, colours, fonts, headers and footers, charts and SmartArt are not shown. The approach follows [doxx](https://github.com/bgreenwell/doxx) (MIT).

- Highlights and comments, like macOS Preview: select text in the note, the live editor or the raw editor, then right-click → Highlight (yellow), Highlight colour › (yellow, green, blue, pink, purple) or Highlight and comment…, or press `m` (highlight) / `Shift+C` (highlight and comment) in the note, `F7` / `F8` in the editor. A comment box opens for comments (Enter saves, Alt+Enter or Ctrl+J starts a new line, Esc cancels). Highlighted text is drawn on its colour (adjusted to the theme so the text stays readable) and a commented highlight ends in a comment marker: hover or click it to read the comment. Right-click a highlight to edit its comment, change its colour, copy the comment or remove the highlight. `Shift+A` switches the outline pane to a list of every highlight in document order (colour, text, comment); Enter or a click jumps to it. Highlights are stored in the note itself and stay readable in Obsidian: `==text==` for yellow, `<mark style="background:#…">text</mark>` for the other colours, and the comment as an Obsidian comment `%%…%%` right after it (line breaks stored as `<br>`). A selection over several lines or table cells becomes one highlight per line or cell, with the comment on the last; code is never highlighted. Changes made from the rendered note are saved at once and can be undone with `u` (redo `Ctrl+R`); in the editor they are ordinary undoable edits. All keys can be remapped (`highlight_selection`, `comment_selection`, `toggle_annotations`, `editor_highlight_selection`, `editor_comment_selection`).

- Live editor: clicking (or dragging) in a rendered line now puts the text cursor on the character under the pointer instead of at the start of the line, through hidden markup (`**`, `_`, backticks, links, `# `, `> ` bars, list markers, task boxes), wide characters, wrapped rows, big headings, nested quotes and table cells. Clicking a bullet, bar or checkbox lands on the start of the text; clicking past the end of a row lands on the end of that line.

- Very light focus highlighting: the focused pane (file tree, content or editor or design canvas, outline or Documentation) gets a faint background tint that fades in over about 150 ms when you switch panes, on top of the existing border highlight. The tint is about 2.5% lighter than the theme background in dark themes and 2.5% darker in light ones; selections, line highlights, code blocks and images keep their own colours. A theme file can override it with `focus_bg` under `[ui]`. Not drawn with `transparent_bg`.
- Blockquotes nest to any depth: `>>`, `> >` and `> > >` (spaces between the markers are optional) draw one `┃` bar per level, in the note view and the live editor, and wrapped lines repeat every bar. Each level is a bar plus one space; set `blockquote_indent = 3` under `[content]` to widen that step (0 to 8 spaces). `>text` without a space and bare `>` lines are quotes too, and a callout can sit inside a quote (`> > [!tip] Title`). In the raw editor every `>` of the nesting is highlighted.
- Row highlighting while editing (plain and live editor, and the design file's Documentation pane): the line holding the cursor gets a distinct background (lighter than the editor background in dark themes, darker in light ones) and the line under the mouse pointer a subtler one. A wrapped line is highlighted on all its rows; selections and syntax colours stay on top, and the cursor line wins over hover. Both colours are derived from the theme background; a theme file can override them with `active_line` and `hover_line` under `[ui.editor]`.
- The file tree has a toolbar row: a directory switcher (`▾ <folder>`) whose drop-down lists the current root, your recent roots and the root's subfolders (click one, or use Up/Down/Enter, to make it the new root; Esc closes), plus New file, New folder, New design (developer mode) and Collapse sidebar buttons. They replace the old create row at the bottom of the list. Collapsing is remembered, and the collapsed rail keeps an expand button at its top. Recent roots are saved in `recent_dirs` under `[general]`.
- The mouse pointer becomes a hand over anything clickable (sidebar rows and create icons, footer buttons, outline rows, links, task checkboxes, headings, picker rows, menu items) and an I-beam over text, using the kitty pointer-shapes protocol (kitty, Ghostty, foot). Set `EKPHOS_POINTER_SHAPES=0` or `1` to force it off or on.
- Right-click context menus everywhere. The items depend on what is under the pointer: notes and folders offer Rename, Duplicate, Move, Copy path, Reveal, Properties and Delete; links, images, diagrams, tasks, headings, outline rows and the editor each offer only what can run there. The menu key or `Shift+F10` opens the menu of the focused item.

## [0.60.20] - 2026-10-06

### Summary

- Code blocks now pick a syntax theme that matches the UI theme: light themes get a light palette and dark themes a dark one, choosing the highest-contrast option against the theme's code background. `syntax_theme` now defaults to `auto`.
- Added a Syntax row to the theme selector (`Ctrl+T`). Press `s` or `S` to cycle through the syntax themes with live preview. The choice is saved per UI theme, and cycling back to Auto clears it.
- Theme files can declare their own `syntax_theme`, and an unknown syntax theme name now shows an error instead of silently falling back.

## [0.60.10] - 2026-10-03

### Summary

- Added Catppuccin (Mocha, Macchiato, Frappé, Latte) and the full Gruvbox family (dark, dark soft, light hard, light, light soft) as official themes.

## [0.60.0] - 2026-10-01

### Summary

- Aligned LaTeX rendering with Obsidian: display equations inside list items, `$$` delimiters that share a line with the equation, `$$...$$` inside prose, unnumbered `align`, `equation`, and `gather`, note-wide `\newcommand` macros, and common MathJax commands such as `\label`, `\eqref`, `\DeclareMathOperator`, `multline`, and `eqnarray`.
- Rendered every equation at one consistent scale, so `\displaystyle` and other tall expressions appear larger than plain inline math and line up with the surrounding text.
- Added Mermaid diagrams. Fenced `mermaid` blocks render inline in the note's theme colors, and `Enter`, `Space`, or a click opens a full-screen viewer with zoom, pan, fit, actual size, light and dark looks, diagram-to-diagram navigation, and shortcuts to edit or copy the source. Diagrams that fail to render show the parse error and their source.
- Added Obsidian callouts. `> [!type] Title` blocks render with a colored bar, icon, and title for every built-in type and alias, and `+`/`-` callouts fold with `Space`, `za`, or a click.
- Added pasting images from the clipboard. Screenshots and copied image files are saved to a configurable `attachments_dir` and linked into the note.
- Fixed `cargo install ekphos` failing on Windows. Windows builds now use the system allocator instead of jemalloc.

## [0.50.20] - 2026-09-20

### Summary

- Added in-app creation for Markdown notes, JSON Canvas files, and Obsidian Bases through the New Document dialog.
- Made Canvas visually authorable with pointer and keyboard context menus, text/file/link/group creation, vault file search, duplication, card deletion, and empty-space double-click creation.
- Added a collapsible Canvas shortcut legend and dedicated, remappable Canvas navigation, zoom, and history keys so global panel focus, history, zen mode, and task view keep their original behavior.
- Expanded LaTeX rendering with `\(...\)` and `\[...\]` delimiters, working `\displaystyle` overrides, and configurable inline equation height.

## [0.50.10] - 2026-09-14

### Announcement

Ekphos is now part of nostacks, a software lab founded by Ekphos’s creator. Ekphos also has a Discord community where you can report bugs, request features, discuss ideas, or just hang out: https://discord.gg/XBDstnqXVb

### Summary

- Added Base and Canvas views, task management, heading folding, and frontmatter templates.
- Added Standard editing, flat interface styling, remappable keybindings, and an in-app “What’s new” dialog.
- Added graphical LaTeX rendering and expanded Markdown presentation.
- Reduced memory and compile costs while improving indexing, images, graphs, clipboard support, and links.

## [0.25.10] - 2026-06-03

### Summary

- Added Wayland clipboard support.
- Fixed graphics-protocol detection before terminal output is redirected.

## [0.25.0] - 2026-05-30

### Summary

- Added daily journals, theme selection, adjustable panels, and internal Markdown links.
- Improved tables, search highlighting, image sizing, and editor reliability.

## [0.20.10] - 2026-02-06

### Summary

- Improved terminal compatibility and packaging across supported platforms.

[Unreleased]: https://github.com/nostacks/ekphos/compare/v0.60.20...HEAD
[0.60.20]: https://github.com/nostacks/ekphos/releases/tag/v0.60.20
[0.60.10]: https://github.com/nostacks/ekphos/releases/tag/v0.60.10
[0.60.0]: https://github.com/nostacks/ekphos/releases/tag/v0.60.0
[0.50.20]: https://github.com/nostacks/ekphos/releases/tag/v0.50.20
[0.50.10]: https://github.com/nostacks/ekphos/releases/tag/v0.50.10
[0.25.10]: https://github.com/nostacks/ekphos/releases/tag/v0.25.10
[0.25.0]: https://github.com/nostacks/ekphos/releases/tag/v0.25.0
[0.20.10]: https://github.com/nostacks/ekphos/releases/tag/v0.20.10
