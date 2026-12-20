mod execution;
mod persistence;

pub use execution::replace_galgame_script_in_transaction;
#[cfg(test)]
use persistence::persist_galgame_script_record;

#[cfg(test)]
mod tests;
