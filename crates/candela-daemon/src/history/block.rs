//! Rows kept in memory until they are written: a column per reading.

use super::format::Summary;
use std::collections::HashMap;

/// A reading as a column shows it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Info {
    pub name: String,
    pub label: String,
    pub unit: String,
}

/// A column: the reading and its cell per row.
#[derive(Clone, Debug)]
pub struct Col<V> {
    pub info: Info,
    pub cells: Vec<Option<V>>,
}

/// Rows of times (seconds since 1970, rising) with a cell per row and column.
#[derive(Clone, Debug)]
pub struct Block<V> {
    pub times: Vec<i64>,
    pub cols: Vec<Col<V>>,
    index: HashMap<String, usize>,
}

impl<V> Default for Block<V> {
    fn default() -> Self {
        Self {
            times: Vec::new(),
            cols: Vec::new(),
            index: HashMap::new(),
        }
    }
}

impl<V: Copy> Block<V> {
    pub fn is_empty(&self) -> bool {
        self.times.is_empty()
    }

    pub fn len(&self) -> usize {
        self.times.len()
    }

    /// The last row's time.
    pub fn last_t(&self) -> Option<i64> {
        self.times.last().copied()
    }

    /// Adds a row at `t` (later than the last) with these readings' values; the
    /// other columns get no value in it.
    pub fn push<'a>(&mut self, t: i64, values: impl IntoIterator<Item = (&'a Info, V)>) {
        self.times.push(t);
        let rows = self.times.len();
        for (info, v) in values {
            let i = match self.index.get(&info.name) {
                Some(&i) => i,
                None => {
                    self.cols.push(Col {
                        info: info.clone(),
                        cells: Vec::with_capacity(rows),
                    });
                    self.index.insert(info.name.clone(), self.cols.len() - 1);
                    self.cols.len() - 1
                }
            };
            let col = &mut self.cols[i];
            if col.cells.len() + 1 < rows {
                col.cells.resize(rows - 1, None);
            }
            if col.cells.len() < rows {
                col.cells.push(Some(v));
            }
        }
        for col in &mut self.cols {
            if col.cells.len() < rows {
                col.cells.resize(rows, None);
            }
        }
    }

    /// Drops the oldest rows beyond `max` (writing has failed for a while).
    pub fn keep_last(&mut self, max: usize) {
        let extra = self.times.len().saturating_sub(max);
        if extra == 0 {
            return;
        }
        self.times.drain(..extra);
        for col in &mut self.cols {
            col.cells.drain(..extra.min(col.cells.len()));
        }
    }

    /// Drops the rows at or after `t`: the clock went back to `t` while they
    /// couldn't be written, and the rows that follow must keep rising.
    pub fn keep_before(&mut self, t: i64) {
        let keep = self.times.partition_point(|x| *x < t);
        self.times.truncate(keep);
        for col in &mut self.cols {
            col.cells.truncate(keep);
        }
    }

    /// The column of `name`.
    #[cfg(test)]
    pub fn col(&self, name: &str) -> Option<&Col<V>> {
        self.index.get(name).map(|&i| &self.cols[i])
    }
}

/// A minute's values of one reading, summed up as they come.
#[derive(Clone, Copy, Debug)]
pub struct Acc {
    pub n: u32,
    pub min: f64,
    pub sum: f64,
    pub max: f64,
}

impl Acc {
    pub fn new(v: f64) -> Self {
        Self { n: 1, min: v, sum: v, max: v }
    }

    pub fn add(&mut self, v: f64) {
        self.n += 1;
        self.min = self.min.min(v);
        self.max = self.max.max(v);
        self.sum += v;
    }

    pub fn summary(&self) -> Summary {
        Summary {
            n: self.n,
            min: self.min,
            avg: self.sum / f64::from(self.n.max(1)),
            max: self.max,
        }
    }
}

/// The minute being summed up: its start (seconds since 1970) and a sum per
/// reading.
#[derive(Clone, Debug, Default)]
pub struct Minute {
    pub t: i64,
    pub cols: Vec<(Info, Acc)>,
    index: HashMap<String, usize>,
}

impl Minute {
    pub fn new(t: i64) -> Self {
        Self {
            t,
            ..Self::default()
        }
    }

    pub fn add(&mut self, info: &Info, v: f64) {
        match self.index.get(&info.name) {
            Some(&i) => self.cols[i].1.add(v),
            None => {
                self.index.insert(info.name.clone(), self.cols.len());
                self.cols.push((info.clone(), Acc::new(v)));
            }
        }
    }

    /// Adds the minute to `block` as a row (when it has any value).
    pub fn finish_into(self, block: &mut Block<Summary>) {
        if self.cols.is_empty() || block.last_t().is_some_and(|t| t >= self.t) {
            return;
        }
        block.push(self.t, self.cols.iter().map(|(info, acc)| (info, acc.summary())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(name: &str) -> Info {
        Info {
            name: name.into(),
            label: name.into(),
            unit: "°C".into(),
        }
    }

    #[test]
    fn columns_line_up_with_the_rows() {
        let (a, b) = (info("a"), info("b"));
        let mut block = Block::default();
        block.push(10, [(&a, 1.0f32)]);
        block.push(11, []);
        block.push(12, [(&b, 2.0), (&a, 3.0)]);
        assert_eq!(block.times, vec![10, 11, 12]);
        assert_eq!(block.col("a").expect("a").cells, vec![Some(1.0), None, Some(3.0)]);
        assert_eq!(block.col("b").expect("b").cells, vec![None, None, Some(2.0)]);
        block.keep_last(2);
        assert_eq!(block.times, vec![11, 12]);
        assert_eq!(block.col("a").expect("a").cells, vec![None, Some(3.0)]);
        assert_eq!(block.col("b").expect("b").cells, vec![None, Some(2.0)]);
    }

    #[test]
    fn a_minute_sums_up_its_seconds() {
        let a = info("a");
        let mut m = Minute::new(60);
        for v in [3.0, 1.0, 2.0] {
            m.add(&a, v);
        }
        let mut block = Block::default();
        m.finish_into(&mut block);
        let s = block.col("a").expect("a").cells[0].expect("summary");
        assert_eq!((s.n, s.min, s.avg, s.max), (3, 1.0, 2.0, 3.0));
        // A minute not after the last row is left out.
        let mut again = Minute::new(60);
        again.add(&a, 5.0);
        again.finish_into(&mut block);
        assert_eq!(block.len(), 1);
    }
}
