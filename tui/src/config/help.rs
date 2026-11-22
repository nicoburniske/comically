pub struct Keybinding {
    pub key: &'static str,
    pub action: &'static str,
    pub docs: &'static str,
}

pub const KEYBINDINGS: &[Keybinding] = &[
            Keybinding {
                key: "↑/↓/j/k",
                action: "navigate files",
                docs: "move through files or the open menu. arrow keys or vim-style navigation both work. use enter to confirm a menu choice and esc to cancel",
            },
            Keybinding {
                key: "v",
                action: "visual select",
                docs: "start a range at the focused file like vim visual mode. move up or down or click a file to extend it, then press space to toggle the whole range and leave visual mode. if every file in the range is checked they all get unchecked, otherwise they all get checked. press v or esc to leave without changes",
            },
            Keybinding {
                key: "space",
                action: "toggle file selection",
                docs: "select or deselect the current focused file in the left pane. selected files show [✓] and will be processed when you press enter",
            },
            Keybinding {
                key: "a",
                action: "toggle all files",
                docs: "select or deselect all files at once. if all files are currently selected, this deselects all. otherwise selects all",
            },
            Keybinding {
                key: "tab / shift+tab",
                action: "prepare / progress",
                docs: "switch between preparing comics and viewing progress. processing continues while you browse files, preview pages or change settings for another batch",
            },
            Keybinding {
                key: "enter",
                action: "process selected comics",
                docs: "process selected files with current settings and open progress. you can return to prepare and submit more comics while processing continues. submitted settings stay fixed for those comics",
            },
            Keybinding {
                key: "r",
                action: "refresh / retry",
                docs: "in prepare, refresh the input folder to find new comics. in progress, retry failed comics with their original settings",
            },
            Keybinding {
                key: "m",
                action: "reading direction",
                docs: "open the reading direction menu:\n\n• left to right: standard western comics\n• right to left: manga style\n\naffects page order in output files",
            },
            Keybinding {
                key: "s",
                action: "spread splitter",
                docs: "choose double-page handling:\n\n• none: keep spreads as-is\n• split: cut spreads into separate pages\n• rotate: rotate spreads 90° for vertical viewing\n• rotate & split: show twice - rotated then split",
            },
            Keybinding {
                key: "c",
                action: "auto crop",
                docs: "choose whether to remove margins automatically. when enabled, detects and removes blank space around page content for better screen fit",
            },
            Keybinding {
                key: "f",
                action: "output format",
                docs: "choose an output format:\n\n• azw3/mobi: amazon kindle format\n• epub: standard e-book format\n• cbz: comic book archive (zip)\n\nnote: mobi forces jpeg image format",
            },
            Keybinding {
                key: "i",
                action: "image format",
                docs: "choose an image format:\n\n• jpeg: lossy, smaller files\n• png: lossless, larger files\n• webp: modern, good compression\n\ndisabled for mobi output",
            },
            Keybinding {
                key: "u",
                action: "quality/compression",
                docs: "select quality setting for adjustment\n\n• jpeg/webp: quality 0-100\n• png: fast/default/best compression\n\nuse ←/→ arrows to adjust value",
            },
            Keybinding {
                key: "b",
                action: "brightness",
                docs: "select brightness for adjustment\n\nrange: -100 to +100\n• negative values: darker image\n• positive values: brighter image\n\nuse ←/→ arrows to adjust",
            },
            Keybinding {
                key: "g",
                action: "gamma",
                docs: "select gamma correction for adjustment\n\nrange: 0.1 to 3.0\n• < 1.0: lower contrast, lifted shadows\n• > 1.0: higher contrast, deeper blacks\n• = 1.0: no adjustment\n\nuse ←/→ arrows to adjust",
            },
            Keybinding {
                key: "←/→",
                action: "adjust values",
                docs: "decrease/increase selected setting (quality, brightness, or gamma)\n\nhold shift for fine adjustments:\n• quality: ±1 instead of ±5\n• brightness: ±1 instead of ±5\n• gamma: ±0.05 instead of ±0.1",
            },
            Keybinding {
                key: "d",
                action: "device presets",
                docs: "open device selector to choose from common e-reader presets. automatically sets optimal dimensions for your target device",
            },
            Keybinding {
                key: "o",
                action: "margin color",
                docs: "choose margin fill when image doesn't fill screen:\n\n• none: preserve original aspect ratio\n• black: fill empty space with black\n• white: fill empty space with white",
            },
            Keybinding {
                key: "h",
                action: "toggle help",
                docs: "show or hide this help menu. press h or esc to close",
            },
            Keybinding {
                key: "q",
                action: "quit",
                docs: "exit the application. any unsaved settings will be lost",
            },
            Keybinding {
                key: "esc",
                action: "cancel/close",
                docs: "context sensitive:\n• close modal dialogs\n• deselect adjustment fields\n• return from progress to prepare",
            },
];
