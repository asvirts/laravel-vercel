/// Errors returned by `laravel-vercel`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The underlying `vercel_runtime` failed, for example while binding its
    /// listener or accepting a connection.
    #[error("vercel runtime error: {0}")]
    Runtime(#[source] vercel_runtime::Error),
}

impl From<vercel_runtime::Error> for Error {
    fn from(error: vercel_runtime::Error) -> Self {
        Self::Runtime(error)
    }
}
