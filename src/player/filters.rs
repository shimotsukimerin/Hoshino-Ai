pub const ALL_FILTERS: &[(&str, &str, &str)] = &[
    ("3d", "3D", "apulsator=hz=0.125"),
    ("bassboost", "BassBoost", "bass=g=10"),
    ("earwax", "Earwax", "earwax"),
    ("echo", "Echo", "aecho=0.8:0.9:1000:0.3"),
    ("flanger", "Flanger", "flanger"),
    ("gate", "Gate", "agate"),
    ("haas", "Haas", "haas"),
    ("karaoke", "Karaoke", "stereotools=mlev=0.03"),
    ("mcompand", "Mcompand", "mcompand"),
    ("nightcore", "NightCore", "aresample=48000,asetrate=48000*1.25"),
    ("phaser", "Phaser", "aphaser=in_gain=0.4"),
    ("reverse", "Reverse", "areverse"),
    ("surround", "Surround", "surround"),
    ("tremolo", "Tremolo", "tremolo"),
    ("vaporwave", "VaporWave", "aresample=48000,asetrate=48000*0.8"),
];

pub fn is_valid_filter(name: &str) -> bool {
    ALL_FILTERS.iter().any(|(id, _, _)| *id == name)
}

pub fn build_ffmpeg_filter_chain(active: &[String]) -> Option<String> {
    let mut parts = Vec::new();
    for name in active {
        if let Some((_, _, expr)) = ALL_FILTERS.iter().find(|(id, _, _)| *id == name.as_str()) {
            parts.push(*expr);
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(","))
    }
}
