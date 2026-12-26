//! Robot datasets on disk, and the bytes an openpi policy server speaks.
//! Nothing here knows about robots beyond those two formats, and everything
//! leaves as data the caller types.

#[cfg(feature = "native")]
mod dataset;
#[cfg(feature = "native")]
mod openpi;
#[cfg(test)]
mod tests;

use monty_vm::native::Package;

pub static PACKAGE: Package = Package {
    name: "robot",
    source: include_str!("../../packages/robot.mt"),
    // Parquet is read in place, which no operation of `Fs` can do.
    through: &["_read_json", "_dataset_columns", "_stats_data", "_cameras"],
    // Every one reads a dataset from a disk or talks to a policy server.
    #[cfg(not(feature = "native"))]
    natives: &[],
    #[cfg(feature = "native")]
    natives: &[
        ("parquet", dataset::parquet),
        ("_read_json", dataset::read_json),
        ("_dataset_columns", dataset::columns),
        ("_stats_data", dataset::stats),
        ("_episode_data", dataset::episode),
        ("_cameras", dataset::cameras),
        ("_frames", dataset::frames),
        ("_open", openpi::open),
        ("_infer", openpi::infer),
        ("_start", openpi::start),
        ("_poll", openpi::poll),
        ("_now", openpi::now),
        ("_wait", openpi::wait),
    ],
};
