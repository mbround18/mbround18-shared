//! Roanoke domain logic. No I/O and no infrastructure: test it here, wire it in `apps/roanoke`.

/// Errors returned by this crate.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The input was empty.
    #[error("name must not be empty")]
    EmptyName,
}

/// Greets `name`.
///
/// # Errors
///
/// [`Error::EmptyName`] when `name` is empty.
pub fn greet(name: &str) -> Result<String, Error> {
    if name.is_empty() {
        return Err(Error::EmptyName);
    }
    Ok(format!("hello, {name}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greets() {
        assert_eq!(greet("world").ok().as_deref(), Some("hello, world"));
        assert!(matches!(greet(""), Err(Error::EmptyName)));
    }
}
