use serde_json::{Number, Value};

/// Recursively rewrites whole-valued JSON numbers as signed integers.
/// Converting through `f64` can lose precision for large integers.
pub fn clean_json_numbers(v: &mut Value) {
    match v {
        Value::Number(n) => {
            if let Some(f) = n.as_f64() && f.fract() == 0.0 {
                *v = Value::Number(Number::from(f as i64));
            }
        }
        Value::Array(arr) => {
            for item in arr {
                clean_json_numbers(item);
            }
        }
        Value::Object(obj) => {
            for val in obj.values_mut() {
                clean_json_numbers(val);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn clean_json_numbers_removes_integral_decimal_suffixes_in_nested_values() {
        let mut value = json!({"numbers":[1.0, -2.0, 0.125], "text":"1.0"});

        clean_json_numbers(&mut value);

        assert_eq!(value, json!({"numbers":[1, -2, 0.125], "text":"1.0"}));
    }

    #[test]
    fn clean_json_numbers_preserves_exact_large_integers() {
        let mut value = json!(9_007_199_254_740_993_i64);

        clean_json_numbers(&mut value);

        assert_eq!(value, json!(9_007_199_254_740_993_i64));
    }
}
