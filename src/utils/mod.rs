pub mod fs;
pub mod hash;
pub mod name;
pub mod paths;
pub mod pool;

use serde_json::Number;

/// Integral values serialize as JSON integers (`10`, not `10.0`).
pub fn json_number(value: f64) -> Number {
    if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 {
        if value < 0.0 {
            (value as i64).into()
        } else {
            (value as u64).into()
        }
    } else {
        Number::from_f64(value).unwrap_or_else(|| 0u64.into())
    }
}
