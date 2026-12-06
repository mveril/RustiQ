use bytesize::ByteSize;
use serde::{Deserialize, Serialize};
use std::{
    fmt::{self, Display, Formatter},
    str::FromStr,
};

/// Memory limit selected for an MP2 calculation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemoryLimit {
    /// Choose a limit from available system memory.
    #[default]
    Auto,
    /// An exact fixed limit in bytes.
    Fixed(ByteSize),
}

impl MemoryLimit {
    /// Parse `auto` or a positive byte size with an explicit unit.
    ///
    /// # Errors
    ///
    /// Returns an error if the input cannot be represented or violates the contract.
    pub fn parse(text: &str) -> Result<Self, String> {
        text.parse()
    }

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

    /// Format a limit without losing any fixed bytes.
    #[must_use]
    pub fn exact(self) -> String {
        self.to_string()
    }
}

impl Display for MemoryLimit {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        let Self::Fixed(size) = self else {
            return formatter.write_str("auto");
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
        Self::parse(&String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl FromStr for MemoryLimit {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        if text.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        if !text.chars().any(|c| c.is_ascii_alphabetic()) {
            return Err("MP2 memory limit requires a unit, for example 512 MiB".into());
        }
        let size = text.parse::<ByteSize>().map_err(|error| error.clone())?;
        Self::try_from(size).map_err(str::to_owned)
    }
}
