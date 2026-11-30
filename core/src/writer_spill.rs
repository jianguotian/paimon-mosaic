// Licensed to the Apache Software Foundation (ASF) under one
// or more contributor license agreements.  See the NOTICE file
// distributed with this work for additional information
// regarding copyright ownership.  The ASF licenses this file
// to you under the Apache License, Version 2.0 (the
// "License"); you may not use this file except in compliance
// with the License.  You may obtain a copy of the License at
//
//   http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing,
// software distributed under the License is distributed on an
// "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY
// KIND, either express or implied.  See the License for the
// specific language governing permissions and limitations
// under the License.

use crate::bucket_writer::BucketWriter;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::Path;

// A row group shares one anonymous scratch file. Each bucket has one range per
// spill, in append order. Only the bucket being encoded is restored.
pub(super) struct Spill {
    file: File,
    threshold: usize,
    end: u64,
    ranges: Vec<Vec<Range<u64>>>,
}

impl Spill {
    pub(super) fn new(directory: &Path, threshold: usize, num_buckets: usize) -> io::Result<Self> {
        if threshold == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "spill threshold must be positive",
            ));
        }
        Ok(Self {
            file: open_scratch_file(directory)?,
            threshold,
            end: 0,
            ranges: vec![Vec::new(); num_buckets],
        })
    }

    pub(super) fn after_batch(&mut self, buckets: &mut [Option<BucketWriter>]) -> io::Result<()> {
        let resident: usize = buckets
            .iter()
            .flatten()
            .map(BucketWriter::spill_capacity)
            .sum();
        if resident >= self.threshold {
            self.write_segments(buckets)?;
        }
        Ok(())
    }

    pub(super) fn has_segments(&self) -> bool {
        self.end != 0
    }

    // Also seal the final tail before replay, so earlier segments can be appended
    // to an empty value buffer in order. Null bitmaps and counts stay in memory.
    pub(super) fn write_segments(
        &mut self,
        buckets: &mut [Option<BucketWriter>],
    ) -> io::Result<()> {
        let mut out = BufWriter::with_capacity(64 * 1024, &mut self.file);
        for (bucket, ranges) in buckets.iter_mut().zip(&mut self.ranges) {
            let Some(bucket) = bucket else { continue };
            if bucket.spill_capacity() == 0 {
                continue;
            }
            let start = self.end;
            self.end += bucket.spill_write(&mut out)?;
            ranges.push(start..self.end);
        }
        out.flush()
    }

    pub(super) fn restore(&mut self, index: usize, bucket: &mut BucketWriter) -> io::Result<bool> {
        let ranges = &mut self.ranges[index];
        let restored = !ranges.is_empty();
        for range in ranges.drain(..) {
            self.file.seek(SeekFrom::Start(range.start))?;
            let length = range.end - range.start;
            let reader = (&mut self.file).take(length);
            let mut input = BufReader::with_capacity(64 * 1024, reader).take(length);
            bucket.spill_read(&mut input)?;
            if input.limit() != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "spill segment length mismatch",
                ));
            }
        }
        Ok(restored)
    }

    pub(super) fn reset(&mut self) -> io::Result<()> {
        if self.has_segments() {
            self.file.set_len(0)?;
            self.file.rewind()?;
            self.end = 0;
        }
        Ok(())
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn open_scratch_file(directory: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    File::options()
        .read(true)
        .write(true)
        .custom_flags(libc::O_TMPFILE)
        .mode(0o600)
        .open(directory)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn open_scratch_file(_: &Path) -> io::Result<File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "writer spill requires Linux or Android",
    ))
}
