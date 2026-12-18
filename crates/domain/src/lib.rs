pub mod command;
pub mod dice;
pub mod events;
pub mod insanity;
mod insanity_tables;
pub mod rules;

pub use command::{parse_command, BotCommand};
pub use dice::{
    random_integer, random_integer_secure, roll, roll_secure, DiceError, DiceLimits,
    RandomIntegerOutcome, RollOutcome, RollTerm, MAX_RANDOM_INTEGER,
};
pub use events::*;
pub use insanity::*;
pub use rules::*;
