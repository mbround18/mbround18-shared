//! Construction from the `mbr-config` clap arg group (feature `clap`).

use mbr_config::args::StaticDirArgs;

use crate::{SiteError, StaticSite};

impl StaticSite {
    /// [`Self::new`] on `args.dir()`: the flag, `STATIC_DIR`, or `./dist`.
    ///
    /// # Errors
    /// As [`Self::new`], including when the default `./dist` is absent. Use
    /// [`Self::try_from_args`] for an API-only service that may ship without a frontend.
    pub fn from_args(args: &StaticDirArgs) -> Result<Self, SiteError> {
        Self::new(args.dir())
    }

    /// [`Self::from_args`], except that a default `./dist` which does not exist is `Ok(None)`
    /// (logged at `info`). A directory given explicitly must be valid.
    ///
    /// # Errors
    /// As [`Self::new`].
    pub fn try_from_args(args: &StaticDirArgs) -> Result<Option<Self>, SiteError> {
        let dir = args.dir();
        if args.static_dir.is_none() && !dir.is_dir() {
            tracing::info!(
                target: crate::service::TARGET,
                dir = %dir.display(),
                "no static dir; API only"
            );
            return Ok(None);
        }
        Self::new(dir).map(Some)
    }
}
