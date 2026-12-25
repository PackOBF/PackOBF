use crate::version::MinecraftVersion;
use clap::{Parser, ValueEnum};
use serde::Deserialize;

#[derive(Parser, Clone, Debug, Deserialize)]
#[group(id = "options")]
pub struct Options {
    // -c/--compression
    #[arg(short('c'), long, value_enum, default_value_t = Compression::Normal)]
    pub compression: Compression,
    // -S/--shader-compression
    #[arg(short('S'), long, value_enum, default_value_t = ShaderCompression::Conservative)]
    pub shader_compression: ShaderCompression,
    // -s/--sound-quality
    #[arg(short('s'), long, value_enum, allow_negative_numbers = true, default_value_t = SoundQuality::Dynamic)]
    pub sound_quality: SoundQuality,
    // -r/--rename-files
    #[arg(short('r'), long)]
    pub rename_files: bool,
    // -b/--block-unzipping
    #[arg(short('b'), long)]
    pub block_unzipping: bool,
    // -C/--corrupt-png-files
    #[arg(short('C'), long)]
    pub corrupt_png_files: bool,
    // -n/num_threads
    #[arg(short('n'), long)]
    pub num_threads: Option<usize>,
    // -t/--target-version
    #[arg(short('t'), long)]
    pub target_version: Option<MinecraftVersion>,
    // -R/--raw-json
    #[arg(short('R'), long)]
    #[serde(default)]
    pub raw_json: bool,
    // -k/--keep-unknown-fields
    #[arg(short('k'), long)]
    #[serde(default)]
    pub keep_unknown_fields: bool,
}

#[derive(ValueEnum, Clone, Debug)]
pub enum Preset {
    Fast,
    Normal,
    Best,
    Ultra,
}

impl Options {
    pub const fn fast() -> Self {
        Self {
            compression: Compression::Fast,
            shader_compression: ShaderCompression::Minify,
            sound_quality: SoundQuality::Original,
            rename_files: false,
            block_unzipping: false,
            corrupt_png_files: true,
            num_threads: None,
            target_version: None,
            raw_json: false,
            keep_unknown_fields: false,
        }
    }

    pub const fn normal() -> Self {
        Self {
            compression: Compression::Normal,
            shader_compression: ShaderCompression::Conservative,
            sound_quality: SoundQuality::Dynamic,
            rename_files: false,
            block_unzipping: false,
            corrupt_png_files: true,
            num_threads: None,
            target_version: None,
            raw_json: false,
            keep_unknown_fields: false,
        }
    }

    pub const fn best() -> Self {
        Self {
            compression: Compression::Best,
            shader_compression: ShaderCompression::Balanced,
            sound_quality: SoundQuality::Dynamic,
            rename_files: true,
            block_unzipping: true,
            corrupt_png_files: true,
            num_threads: None,
            target_version: None,
            raw_json: false,
            keep_unknown_fields: false,
        }
    }

    pub const fn ultra() -> Self {
        Self {
            compression: Compression::Ultra,
            shader_compression: ShaderCompression::Aggressive,
            sound_quality: SoundQuality::Dynamic,
            rename_files: true,
            block_unzipping: true,
            corrupt_png_files: true,
            num_threads: None,
            target_version: None,
            raw_json: false,
            keep_unknown_fields: false,
        }
    }

    pub const fn from_preset(preset: Preset) -> Self {
        match preset {
            Preset::Fast => Self::fast(),
            Preset::Normal => Self::normal(),
            Preset::Best => Self::best(),
            Preset::Ultra => Self::ultra(),
        }
    }
}

#[repr(u8)]
#[derive(ValueEnum, Clone, Debug, Copy, Deserialize)]
pub enum Compression {
    Fast = 0,
    Normal = 1,
    Best = 2,
    Ultra = 3,
}

impl Compression {
    pub const fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Normal,
            2 => Self::Best,
            3 => Self::Ultra,
            _ => Self::Fast,
        }
    }
}

#[repr(u8)]
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum ShaderCompression {
    /// Shaders are copied unchanged.
    None = 0,
    /// Lossless minification: the shader structure is unchanged.
    Minify = 1,
    /// Minify, and rename private symbols (locals, parameters, and globals no shared include uses).
    Conservative = 2,
    /// Conservative, plus coordinated renaming across includes and proven size-reducing rewrites.
    Balanced = 3,
    /// Balanced, plus further proven size-reducing structural rewrites.
    Aggressive = 4,
}

impl ShaderCompression {
    pub const fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Minify,
            2 => Self::Conservative,
            3 => Self::Balanced,
            4 => Self::Aggressive,
            _ => Self::None,
        }
    }

    /// The mcglsl obfuscation profile, or `None` when shaders are not obfuscated.
    pub const fn profile(self) -> Option<mcglsl::Profile> {
        match self {
            Self::None | Self::Minify => None,
            Self::Conservative => Some(mcglsl::Profile::Conservative),
            Self::Balanced => Some(mcglsl::Profile::Balanced),
            Self::Aggressive => Some(mcglsl::Profile::Aggressive),
        }
    }
}

#[repr(u8)]
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq, Deserialize)]
pub enum SoundQuality {
    Original = 0,
    Dynamic = 1,
    #[value(name = "-1")]
    MinusOne = 2,
    #[value(name = "0")]
    Zero = 3,
    #[value(name = "1")]
    One = 4,
    #[value(name = "2")]
    Two = 5,
    #[value(name = "3")]
    Three = 6,
    #[value(name = "4")]
    Four = 7,
    #[value(name = "5")]
    Five = 8,
    #[value(name = "6")]
    Six = 9,
    #[value(name = "7")]
    Seven = 10,
    #[value(name = "8")]
    Eight = 11,
    #[value(name = "9")]
    Nine = 12,
    #[value(name = "10")]
    Ten = 13,
}

impl SoundQuality {
    pub const fn value(&self) -> Option<f32> {
        match self {
            Self::MinusOne => Some(-0.1),
            Self::Zero => Some(0.0),
            Self::One => Some(0.1),
            Self::Two => Some(0.2),
            Self::Three => Some(0.3),
            Self::Four => Some(0.4),
            Self::Five => Some(0.5),
            Self::Six => Some(0.6),
            Self::Seven => Some(0.7),
            Self::Eight => Some(0.8),
            Self::Nine => Some(0.9),
            Self::Ten => Some(1.0),
            _ => None,
        }
    }

    pub(crate) fn dynamic_quality(duration: f64) -> f32 {
        match duration {
            d if d < 2.0 => 0.1,
            d if d < 10.0 => 0.2,
            d if d < 120.0 => 0.3,
            _ => 0.4,
        }
    }
}
