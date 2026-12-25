use clap::ValueEnum;
use serde::Deserialize;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

#[repr(u8)]
#[derive(ValueEnum, Clone, Debug, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub enum MinecraftVersion {
    V1_21_1 = 34,
    V1_21_2 = 42,
    V1_21_4 = 46,
    V1_21_5 = 55,
    V1_21_6 = 63,
    V1_21_7 = 64,
    V1_21_9 = 69,
    V1_21_11 = 75,
    V26_1 = 84,
    V26_2 = 88,
    V26_3 = 97,
    V26_4 = 104,
}

impl MinecraftVersion {
    pub const fn from_u8(value: u8) -> Option<Self> {
        match value {
            34 => Some(Self::V1_21_1),
            42 => Some(Self::V1_21_2),
            46 => Some(Self::V1_21_4),
            55 => Some(Self::V1_21_5),
            63 => Some(Self::V1_21_6),
            64 => Some(Self::V1_21_7),
            69 => Some(Self::V1_21_9),
            75 => Some(Self::V1_21_11),
            84 => Some(Self::V26_1),
            88 => Some(Self::V26_2),
            97 => Some(Self::V26_3),
            104 => Some(Self::V26_4),
            _ => None,
        }
    }

    pub fn to_mc_version(self) -> vanilla_mcdoc_rs::McVersion {
        match self {
            Self::V1_21_1 => vanilla_mcdoc_rs::McVersion::new(&[1, 21, 1]),
            Self::V1_21_2 => vanilla_mcdoc_rs::McVersion::new(&[1, 21, 2]),
            Self::V1_21_4 => vanilla_mcdoc_rs::McVersion::new(&[1, 21, 4]),
            Self::V1_21_5 => vanilla_mcdoc_rs::McVersion::new(&[1, 21, 5]),
            Self::V1_21_6 => vanilla_mcdoc_rs::McVersion::new(&[1, 21, 6]),
            Self::V1_21_7 => vanilla_mcdoc_rs::McVersion::new(&[1, 21, 7]),
            Self::V1_21_9 => vanilla_mcdoc_rs::McVersion::new(&[1, 21, 9]),
            Self::V1_21_11 => vanilla_mcdoc_rs::McVersion::new(&[1, 21, 11]),
            Self::V26_1 => vanilla_mcdoc_rs::McVersion::new(&[26, 1]),
            Self::V26_2 => vanilla_mcdoc_rs::McVersion::new(&[26, 2]),
            Self::V26_3 => vanilla_mcdoc_rs::McVersion::new(&[26, 3]),
            Self::V26_4 => vanilla_mcdoc_rs::McVersion::new(&[26, 4]),
        }
    }
}

pub static TARGET_VERSION: LazyLock<AtomicU8> = LazyLock::new(|| AtomicU8::new(0));

pub fn set_target_version(version: u8) {
    TARGET_VERSION.store(version, Ordering::Relaxed);
}

pub fn get_version() -> u8 {
    TARGET_VERSION.load(Ordering::Relaxed)
}

pub fn get_target_mc_version() -> Option<vanilla_mcdoc_rs::McVersion> {
    MinecraftVersion::from_u8(get_version()).map(MinecraftVersion::to_mc_version)
}
