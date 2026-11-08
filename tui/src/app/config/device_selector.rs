use std::borrow::Cow;

use comically_core::DevicePreset;

pub const DEVICE_PRESETS: &[DevicePreset] = &[
    DevicePreset {
        name: Cow::Borrowed("Kindle PW 11"),
        dimensions: (1236, 1648),
    },
    DevicePreset {
        name: Cow::Borrowed("Kindle PW 12"),
        dimensions: (1264, 1680),
    },
    DevicePreset {
        name: Cow::Borrowed("Kindle Oasis"),
        dimensions: (1264, 1680),
    },
    DevicePreset {
        name: Cow::Borrowed("Kindle Scribe"),
        dimensions: (1860, 2480),
    },
    DevicePreset {
        name: Cow::Borrowed("Kindle Basic"),
        dimensions: (600, 800),
    },
    DevicePreset {
        name: Cow::Borrowed("Kindle 11"),
        dimensions: (1072, 1448),
    },
    DevicePreset {
        name: Cow::Borrowed("Kobo Clara HD"),
        dimensions: (1072, 1448),
    },
    DevicePreset {
        name: Cow::Borrowed("Kobo Clara 2E"),
        dimensions: (1072, 1448),
    },
    DevicePreset {
        name: Cow::Borrowed("Kobo Libra 2"),
        dimensions: (1264, 1680),
    },
    DevicePreset {
        name: Cow::Borrowed("Kobo Sage"),
        dimensions: (1440, 1920),
    },
    DevicePreset {
        name: Cow::Borrowed("Kobo Elipsa"),
        dimensions: (1404, 1872),
    },
    DevicePreset {
        name: Cow::Borrowed("reMarkable 2"),
        dimensions: (1404, 1872),
    },
    DevicePreset {
        name: Cow::Borrowed("iPad Mini"),
        dimensions: (1488, 2266),
    },
    DevicePreset {
        name: Cow::Borrowed("iPad 10.9"),
        dimensions: (1640, 2360),
    },
    DevicePreset {
        name: Cow::Borrowed("iPad Pro 11"),
        dimensions: (1668, 2388),
    },
    DevicePreset {
        name: Cow::Borrowed("Onyx Boox Nova"),
        dimensions: (1200, 1600),
    },
    DevicePreset {
        name: Cow::Borrowed("Onyx Boox Note"),
        dimensions: (1404, 1872),
    },
    DevicePreset {
        name: Cow::Borrowed("PocketBook Era"),
        dimensions: (1200, 1600),
    },
];
