use pest::iterators::Pair;
use pest::Parser;
use pest_derive::Parser;
use rand::{CryptoRng, Rng};
use rand_chacha::rand_core::SeedableRng;
use rand_chacha::ChaCha20Rng;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Parser)]
#[grammar_inline = r#"
WHITESPACE = _{ " " | "\t" | "\r" | "\n" }
expression = { SOI ~ sum ~ EOI }
sum = { product ~ (add_op ~ product)* }
product = { unary ~ (mul_op ~ unary)* }
unary = { minus* ~ atom }
atom = { dice | integer | "(" ~ sum ~ ")" }
dice = { integer? ~ ("d" | "D") ~ integer }
integer = @{ ASCII_DIGIT+ }
add_op = { "+" | "-" }
mul_op = { "*" | "/" }
minus = { "-" }
"#]
struct DiceParser;

#[derive(Debug, Clone, Copy)]
pub struct DiceLimits {
    pub max_expression_len: usize,
    pub max_dice: u32,
    pub max_faces: u32,
    pub max_total_rolls: u32,
    pub max_depth: u8,
    pub max_abs_value: i64,
}

impl Default for DiceLimits {
    fn default() -> Self {
        Self {
            max_expression_len: 256,
            max_dice: 100,
            max_faces: 100_000,
            max_total_rolls: 500,
            max_depth: 16,
            max_abs_value: 1_000_000_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RollTerm {
    pub notation: String,
    pub faces: u32,
    pub results: Vec<u32>,
    pub subtotal: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RollOutcome {
    pub expression: String,
    pub value: i64,
    pub terms: Vec<RollTerm>,
    pub algorithm: String,
}

pub const MAX_RANDOM_INTEGER: u32 = 1_000_000_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RandomIntegerOutcome {
    pub minimum: u32,
    pub maximum: u32,
    pub value: u32,
    pub algorithm: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DiceError {
    #[error("expression is empty or too long")]
    InvalidLength,
    #[error("invalid dice expression")]
    InvalidSyntax,
    #[error("dice count, faces, or nesting exceeds limits")]
    LimitExceeded,
    #[error("arithmetic overflow")]
    Overflow,
    #[error("division by zero")]
    DivisionByZero,
}

#[derive(Default)]
struct EvalState {
    total_rolls: u32,
    terms: Vec<RollTerm>,
}

pub fn roll_secure(expression: &str, limits: DiceLimits) -> Result<RollOutcome, DiceError> {
    let mut rng = ChaCha20Rng::from_entropy();
    roll(expression, &mut rng, limits)
}

pub fn random_integer_secure(upper: u32) -> Result<RandomIntegerOutcome, DiceError> {
    let mut rng = ChaCha20Rng::from_entropy();
    random_integer(upper, &mut rng)
}

pub fn random_integer<R: Rng + CryptoRng>(
    upper: u32,
    rng: &mut R,
) -> Result<RandomIntegerOutcome, DiceError> {
    if !(1..=MAX_RANDOM_INTEGER).contains(&upper) {
        return Err(DiceError::LimitExceeded);
    }
    Ok(RandomIntegerOutcome {
        minimum: 1,
        maximum: upper,
        value: rng.gen_range(1..=upper),
        algorithm: "chacha20-random-integer-v1".into(),
    })
}

pub fn roll<R: Rng + CryptoRng>(
    expression: &str,
    rng: &mut R,
    limits: DiceLimits,
) -> Result<RollOutcome, DiceError> {
    if expression.is_empty() || expression.len() > limits.max_expression_len {
        return Err(DiceError::InvalidLength);
    }
    let mut pairs =
        DiceParser::parse(Rule::expression, expression).map_err(|_| DiceError::InvalidSyntax)?;
    let root = pairs.next().ok_or(DiceError::InvalidSyntax)?;
    let sum = root.into_inner().next().ok_or(DiceError::InvalidSyntax)?;
    let mut state = EvalState::default();
    let value = eval(sum, rng, limits, &mut state, 0)?;
    ensure_value(value, limits)?;
    Ok(RollOutcome {
        expression: expression.to_owned(),
        value,
        terms: state.terms,
        algorithm: "chacha20-v1".into(),
    })
}

fn eval<R: Rng + CryptoRng>(
    pair: Pair<'_, Rule>,
    rng: &mut R,
    limits: DiceLimits,
    state: &mut EvalState,
    depth: u8,
) -> Result<i64, DiceError> {
    if depth > limits.max_depth {
        return Err(DiceError::LimitExceeded);
    }
    match pair.as_rule() {
        Rule::sum | Rule::product => {
            let is_sum = pair.as_rule() == Rule::sum;
            let mut inner = pair.into_inner();
            let first = inner.next().ok_or(DiceError::InvalidSyntax)?;
            let mut value = eval(first, rng, limits, state, depth + 1)?;
            while let Some(op) = inner.next() {
                let rhs = eval(
                    inner.next().ok_or(DiceError::InvalidSyntax)?,
                    rng,
                    limits,
                    state,
                    depth + 1,
                )?;
                value = match (is_sum, op.as_str()) {
                    (true, "+") => value.checked_add(rhs),
                    (true, "-") => value.checked_sub(rhs),
                    (false, "*") => value.checked_mul(rhs),
                    (false, "/") if rhs == 0 => return Err(DiceError::DivisionByZero),
                    (false, "/") => value.checked_div(rhs),
                    _ => None,
                }
                .ok_or(DiceError::Overflow)?;
                ensure_value(value, limits)?;
            }
            Ok(value)
        }
        Rule::unary => {
            let mut negative = false;
            let mut atom = None;
            for child in pair.into_inner() {
                if child.as_rule() == Rule::minus {
                    negative = !negative;
                } else {
                    atom = Some(child);
                }
            }
            let value = eval(
                atom.ok_or(DiceError::InvalidSyntax)?,
                rng,
                limits,
                state,
                depth + 1,
            )?;
            if negative {
                value.checked_neg().ok_or(DiceError::Overflow)
            } else {
                Ok(value)
            }
        }
        Rule::atom => eval(
            pair.into_inner().next().ok_or(DiceError::InvalidSyntax)?,
            rng,
            limits,
            state,
            depth + 1,
        ),
        Rule::integer => pair
            .as_str()
            .parse::<i64>()
            .map_err(|_| DiceError::Overflow),
        Rule::dice => {
            let notation = pair.as_str().to_ascii_lowercase();
            let values: Vec<u32> = pair
                .into_inner()
                .filter(|p| p.as_rule() == Rule::integer)
                .map(|p| p.as_str().parse::<u32>().map_err(|_| DiceError::Overflow))
                .collect::<Result<_, _>>()?;
            let (count, faces) = match values.as_slice() {
                [faces] => (1, *faces),
                [count, faces] => (*count, *faces),
                _ => return Err(DiceError::InvalidSyntax),
            };
            if count == 0 || faces == 0 || count > limits.max_dice || faces > limits.max_faces {
                return Err(DiceError::LimitExceeded);
            }
            state.total_rolls = state
                .total_rolls
                .checked_add(count)
                .ok_or(DiceError::LimitExceeded)?;
            if state.total_rolls > limits.max_total_rolls {
                return Err(DiceError::LimitExceeded);
            }
            let results: Vec<u32> = (0..count).map(|_| rng.gen_range(1..=faces)).collect();
            let subtotal = results.iter().map(|v| i64::from(*v)).sum();
            state.terms.push(RollTerm {
                notation,
                faces,
                results,
                subtotal,
            });
            Ok(subtotal)
        }
        _ => Err(DiceError::InvalidSyntax),
    }
}

fn ensure_value(value: i64, limits: DiceLimits) -> Result<(), DiceError> {
    if value.unsigned_abs() > limits.max_abs_value as u64 {
        Err(DiceError::LimitExceeded)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    #[test]
    fn respects_precedence_and_records_dice() {
        let mut rng = ChaCha20Rng::seed_from_u64(42);
        let result = roll("2d6+3*2", &mut rng, DiceLimits::default()).unwrap();
        assert_eq!(result.terms.len(), 1);
        assert!((8..=18).contains(&result.value));
        assert_eq!(result.terms[0].results.len(), 2);
    }

    #[test]
    fn blocks_pathological_input() {
        let mut rng = ChaCha20Rng::seed_from_u64(1);
        assert_eq!(
            roll("999d6", &mut rng, DiceLimits::default()),
            Err(DiceError::LimitExceeded)
        );
        assert_eq!(
            roll("1/0", &mut rng, DiceLimits::default()),
            Err(DiceError::DivisionByZero)
        );
    }

    #[test]
    fn random_integer_is_bounded_reproducible_and_rejects_invalid_ranges() {
        let mut first = ChaCha20Rng::seed_from_u64(27);
        let mut second = ChaCha20Rng::seed_from_u64(27);
        let first_result = random_integer(10, &mut first).unwrap();
        let second_result = random_integer(10, &mut second).unwrap();

        assert_eq!(first_result, second_result);
        assert!((1..=10).contains(&first_result.value));
        assert_eq!(random_integer(0, &mut first), Err(DiceError::LimitExceeded));
        assert_eq!(
            random_integer(MAX_RANDOM_INTEGER + 1, &mut first),
            Err(DiceError::LimitExceeded)
        );
    }
}
