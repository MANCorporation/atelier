# Atelier

The place to make apps for MAN: draw the window, write what it does, press **Build**, and get a
`.satch` that works on every MAN computer.

Download [Atelier.satch](https://github.com/MANCorporation/atelier/releases/latest/download/Atelier.satch)
and open it; MAN asks if you want to add it. It needs MAN 10 TEST 14 or newer, which is not out yet,
on a PC with an Intel or AMD processor.

- **Draw.** Drag glass, buttons, words, fields and pictures anywhere in the window. Pink lines
  show when things line up. It is the real window, in MAN's glass, not a sketch of one.
- **Write.** Double-click a button and you are in the code that runs when it is pressed. The
  editor knows Rust: it finishes words, adds missing `use` lines, renames everywhere, tidies up.
- **Understand.** Every problem says which file and line it is in, shows that line, says what it
  means in plain words and how to fix it. Often there is a *Fix It* button.
- **Run** (Ctrl+R) opens the app in the same sandbox your users have. **Build** (Ctrl+Shift+B)
  makes the signed `.satch`; Ctrl+Shift+R also puts it into your Satchels folder.
- **App Settings** is a form for the name, the permissions with their reasons, keys that work
  everywhere, and actions in the launcher.
- **Plugins** are Satchels too: *File → New App → New Plugin*. They run in the sandbox and get
  the open file only when you use one of their commands.

Closing a tab or running the app saves your files by itself; Undo still works while the tab is open.

## In a sandbox itself

Atelier is a Satchel like the apps it makes. It sees the folder **Atelier** in your home folder and
none of your other files. MAN runs what you build, each app in a sandbox of its own, and asks before
adding it to your Satchels. The [Satchel SDK](https://github.com/MANCorporation/satchel-sdk) comes with it.

Your developer key is `Atelier/.developer.key`. Updates of your apps must be signed with the same
key, so **keep a copy safe and never share it**.

## Building Atelier

Put this folder beside [satchel-sdk](https://github.com/MANCorporation/satchel-sdk), then:

    sudo apt install libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev
    cargo run --release

`./build-satch.sh` makes `Atelier.satch`, with the SDK in it. Only MAN Corporation’s key can sign it.
Atelier needs Rust (rustup) and offers to set it up.

| File | What is in it |
| --- | --- |
| `src/design.rs`, `elements.rs`, `code.rs` | the design file, the library of elements, writing Rust lines (tested) |
| `src/designer.rs` | drawing windows: moving, sizes, lining up, the inspector |
| `src/editor.rs`, `lsp.rs` | the code editor and rust-analyzer |
| `src/window.rs` | the project window: menus, tabs, building, issues, output |
| `src/info.rs` | satchel.toml as a form |
| `src/plugins.rs` | plugins in their sandbox |
| `src/host.rs` | what MAN does for it outside its sandbox |

## Licence

Copyright © 2026 MAN Corporation. All rights reserved, see [LICENSE](LICENSE): you can use Atelier
free of charge and read its source. What you make with it is yours. The
[Satchel SDK](https://github.com/MANCorporation/satchel-sdk) is under the MIT License.
