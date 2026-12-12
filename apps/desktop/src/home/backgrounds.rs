pub const DEFAULT: &str = "default";

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub thumbnail: &'static [u8],
}

pub const PRESETS: &[Preset] = &[
    Preset {
        id: DEFAULT,
        name: "Default",
        thumbnail: include_bytes!("../../assets/home/thumbnails/clouds-sunlit-ascii.jpg"),
    },
    Preset {
        id: "starry-columns",
        name: "Starry Columns",
        thumbnail: include_bytes!("../../assets/home/thumbnails/starry-columns.jpg"),
    },
    Preset {
        id: "pantheon-rain",
        name: "Pantheon",
        thumbnail: include_bytes!("../../assets/home/thumbnails/pantheon-rain.jpg"),
    },
    Preset {
        id: "aqueduct-canyon",
        name: "Aqueduct",
        thumbnail: include_bytes!("../../assets/home/thumbnails/aqueduct-canyon.jpg"),
    },
    Preset {
        id: "vaulted-sanctum",
        name: "Sanctum",
        thumbnail: include_bytes!("../../assets/home/thumbnails/vaulted-sanctum.jpg"),
    },
    Preset {
        id: "marble-hall",
        name: "Marble Hall",
        thumbnail: include_bytes!("../../assets/home/thumbnails/marble-hall.jpg"),
    },
    Preset {
        id: "athena-clouds",
        name: "Olympus",
        thumbnail: include_bytes!("../../assets/home/thumbnails/athena-clouds.jpg"),
    },
    Preset {
        id: "snowy-forum",
        name: "Winter Forum",
        thumbnail: include_bytes!("../../assets/home/thumbnails/snowy-forum.jpg"),
    },
    Preset {
        id: "misty-arch",
        name: "Triumphal Arch",
        thumbnail: include_bytes!("../../assets/home/thumbnails/misty-arch.jpg"),
    },
];

pub const DEFAULT_DARK_THUMBNAIL: &[u8] =
    include_bytes!("../../assets/home/thumbnails/black-hole-ascii.jpg");

pub fn normalized(id: &str) -> &'static str {
    PRESETS
        .iter()
        .find(|preset| preset.id == id)
        .map_or(DEFAULT, |preset| preset.id)
}

pub fn bytes(id: &str, dark: bool) -> &'static [u8] {
    match id {
        "starry-columns" => include_bytes!("../../assets/home/backgrounds/starry-columns.jpg"),
        "pantheon-rain" => include_bytes!("../../assets/home/backgrounds/pantheon-rain.jpg"),
        "aqueduct-canyon" => include_bytes!("../../assets/home/backgrounds/aqueduct-canyon.jpg"),
        "vaulted-sanctum" => include_bytes!("../../assets/home/backgrounds/vaulted-sanctum.jpg"),
        "marble-hall" => include_bytes!("../../assets/home/backgrounds/marble-hall.jpg"),
        "athena-clouds" => include_bytes!("../../assets/home/backgrounds/athena-clouds.jpg"),
        "snowy-forum" => include_bytes!("../../assets/home/backgrounds/snowy-forum.jpg"),
        "misty-arch" => include_bytes!("../../assets/home/backgrounds/misty-arch.jpg"),
        _ if dark => include_bytes!("../../assets/black-hole-ascii.png"),
        _ => include_bytes!("../../assets/clouds-sunlit-ascii.png"),
    }
}
