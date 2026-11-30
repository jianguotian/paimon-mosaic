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

/// Reserve once per batch, with geometric growth and a caller-supplied ceiling.
/// Smaller growth avoids nearly doubling thousands of simultaneously live columns.
pub(crate) fn reserve_for_append(buffer: &mut Vec<u8>, additional: usize, limit: usize) {
    let required = buffer
        .len()
        .checked_add(additional)
        .expect("buffer overflow");
    debug_assert!(required <= limit);
    if required > buffer.capacity() {
        let grown = buffer.capacity().saturating_add(buffer.capacity() / 2);
        let target = required.max(grown.min(limit));
        buffer.reserve_exact(target - buffer.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_appends_preserve_data_without_reallocating_each_time() {
        let mut buffer = Vec::new();
        let mut grows = 0;
        for i in 0..10_000 {
            let before = buffer.capacity();
            reserve_for_append(&mut buffer, 1, usize::MAX);
            grows += usize::from(buffer.capacity() != before);
            buffer.push(i as u8);
        }
        assert_eq!(buffer, (0..10_000).map(|i| i as u8).collect::<Vec<_>>());
        assert!(grows < 30, "capacity grew {grows} times");
        assert!(buffer.capacity() < 15_000);
        let capacity = buffer.capacity();
        buffer.clear();
        reserve_for_append(&mut buffer, 10_000, usize::MAX);
        assert_eq!(buffer.capacity(), capacity);
    }

    #[test]
    fn batch_growth_stops_at_the_block_ceiling() {
        let mut buffer = vec![7; 3000];
        reserve_for_append(&mut buffer, 1000, 4096);
        buffer.resize(4000, 8);
        assert_eq!(&buffer[..3000], &[7; 3000]);
        assert_eq!(&buffer[3000..], &[8; 1000]);
        assert_eq!(buffer.capacity(), 4096);
    }
}
