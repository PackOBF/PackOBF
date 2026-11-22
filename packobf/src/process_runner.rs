pub struct ProcessRunner {
    #[cfg(not(feature = "web"))]
    pool: rayon::ThreadPool,
}

impl ProcessRunner {
    pub fn new(
        num_threads: Option<usize>,
    ) -> Result<Self, rayon::ThreadPoolBuildError> {
        #[cfg(not(feature = "web"))]
        {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(num_threads.unwrap_or(0))
                .build()?;

            Ok(Self { pool })
        }

        #[cfg(feature = "web")]
        {
            // The browser chooses this during initThreadPool().
            let _ = num_threads;
            Ok(Self {})
        }
    }

    pub fn install<F, R>(&self, work: F) -> R
    where
        F: FnOnce() -> R + Send,
        R: Send,
    {
        #[cfg(not(feature = "web"))]
        {
            self.pool.install(work)
        }

        #[cfg(feature = "web")]
        {
            work()
        }
    }

    pub fn spawn_fifo<F>(&self, work: F)
    where
        F: FnOnce() + Send + 'static,
    {
        #[cfg(not(feature = "web"))]
        {
            self.pool.spawn_fifo(work);
        }

        #[cfg(feature = "web")]
        {
            rayon::spawn_fifo(work);
        }
    }
}