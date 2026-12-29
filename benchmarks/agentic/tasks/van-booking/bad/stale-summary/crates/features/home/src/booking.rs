/// The driver, once both fields are right.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Driver {
    /// Name without surrounding spaces.
    pub name: String,
    /// Age in years.
    pub age: u32,
}

/// The days, once both fields are right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Days {
    /// First day of the month.
    pub pickup: u32,
    /// Last day of the month.
    pub back: u32,
}

/// Name without surrounding spaces.
pub fn name(text: &str) -> Result<String, String> {
    let name = text.trim();
    if name.is_empty() { Err("Enter the driver's name".to_string()) } else { Ok(name.to_string()) }
}

fn number(text: &str, min: u32, max: u32, error: &str) -> Result<u32, String> {
    text.trim().parse().ok().filter(|n| (min..=max).contains(n)).ok_or_else(|| error.to_string())
}

/// Age in years.
pub fn age(text: &str) -> Result<u32, String> {
    number(text, 21, 80, "Drivers must be 21 to 80 years old")
}

/// Pick-up day.
pub fn pickup(text: &str) -> Result<u32, String> {
    number(text, 1, 30, "Pick-up must be a day from 1 to 30")
}

/// Return day, after `pickup` when that is known.
pub fn back(text: &str, pickup: Option<u32>) -> Result<u32, String> {
    number(text, pickup.unwrap_or(1) + 1, 31, "Return must be a later day, up to 31")
}

impl Days {
    /// Length of the rental.
    pub fn count(self) -> u32 {
        self.back.saturating_sub(self.pickup)
    }

    /// Price in dollars: every seventh day is free, but not its insurance.
    pub fn cost(self, insured: bool) -> u32 {
        let days = self.count();
        (days - days / 7) * 45 + if insured { days * 8 } else { 0 }
    }
}
