use bytesize::ByteSize;
use serde::{Deserialize, Serialize};
use std::{
    fmt::{self, Display, Formatter},
    str::FromStr,
};

/// Memory limit selected for a calculation resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemoryLimit {
    /// Choose a limit from available system memory.
    #[default]
    Auto,
    /// An exact fixed limit in bytes.
    Fixed(ByteSize),
    /// A percentage of currently available memory.
    Percentage(MemoryPercentage),
}

impl MemoryLimit {
    /// Check that a fixed size is positive and fits the addressable range.
    ///
    /// # Errors
    ///
    /// Returns an error for zero or a size greater than `isize::MAX`.
    pub fn validate(self) -> Result<(), &'static str> {
        if matches!(self, Self::Fixed(size) if size.as_u64() == 0 || size.as_u64() > isize::MAX as u64)
        {
            return Err("MP2 memory limit must be positive and fit the addressable range");
        }
        Ok(())
    }
}

impl Display for MemoryLimit {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        let size = match self {
            Self::Auto => return formatter.write_str("auto"),
            Self::Percentage(percent) => return write!(formatter, "{}%", percent.get()),
            Self::Fixed(size) => size,
        };
        let bytes = size.as_u64();
        for (unit, scale) in [("GiB", 1u64 << 30), ("MiB", 1 << 20), ("KiB", 1 << 10)] {
            if bytes % scale == 0 {
                return write!(formatter, "{} {unit}", bytes / scale);
            }
        }
        write!(formatter, "{bytes} B")
    }
}

impl TryFrom<ByteSize> for MemoryLimit {
    type Error = &'static str;

    fn try_from(size: ByteSize) -> Result<Self, Self::Error> {
        let limit = Self::Fixed(size);
        limit.validate()?;
        Ok(limit)
    }
}

impl Serialize for MemoryLimit {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.validate().map_err(serde::ser::Error::custom)?;
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for MemoryLimit {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

impl FromStr for MemoryLimit {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        if text.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        if text.contains('%') {
            return text
                .strip_suffix('%')
                .map(str::trim_end)
                .filter(|percent| percent.bytes().all(|byte| byte.is_ascii_digit()))
                .and_then(|percent| percent.parse::<u8>().ok())
                .and_then(MemoryPercentage::new)
                .map(Self::Percentage)
                .ok_or_else(|| {
                    "MP2 memory limit percentage must be an integer from 1% through 100%".into()
                });
        }
        if !text.chars().any(|c| c.is_ascii_alphabetic()) {
            return Err("MP2 memory limit requires a unit, for example 512 MiB".into());
        }
        let size = text.parse::<ByteSize>().map_err(|error| error.clone())?;
        Self::try_from(size).map_err(str::to_owned)
    }
}

/// An integer percentage of currently available memory, from 1 through 100.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryPercentage(u8);

impl MemoryPercentage {
    /// Constructs a percentage if it is in the supported range.
    #[must_use]
    pub const fn new(value: u8) -> Option<Self> {
        if value >= 1 && value <= 100 {
            Some(Self(value))
        } else {
            None
        }
    }

    /// Returns the integer percentage.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}
