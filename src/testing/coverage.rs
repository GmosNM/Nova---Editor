use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverageStatus {
    None,
    Covered,
    Uncovered,
    Partial,
}

impl CoverageStatus {
    pub fn color_key(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Covered => 1,
            Self::Uncovered => 2,
            Self::Partial => 3,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchCoverage {
    pub branch: String,
    pub taken: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineCoverage {
    pub hits: u64,
    pub branches: Vec<BranchCoverage>,
}

impl LineCoverage {
    pub fn status(&self) -> CoverageStatus {
        if self.branches.is_empty() {
            if self.hits > 0 {
                CoverageStatus::Covered
            } else {
                CoverageStatus::Uncovered
            }
        } else if !self.branches.iter().any(|branch| branch.taken) && self.hits == 0 {
            CoverageStatus::Uncovered
        } else if self.branches.iter().all(|branch| branch.taken) {
            if self.hits > 0 {
                CoverageStatus::Covered
            } else {
                CoverageStatus::Partial
            }
        } else {
            CoverageStatus::Partial
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileCoverage {
    pub lines: BTreeMap<usize, LineCoverage>,
}

impl FileCoverage {
    pub fn status(&self, line: usize) -> CoverageStatus {
        self.lines
            .get(&line)
            .map(LineCoverage::status)
            .unwrap_or(CoverageStatus::None)
    }

    pub fn uncovered_lines(&self) -> Vec<usize> {
        self.lines
            .iter()
            .filter(|(_, coverage)| coverage.status() == CoverageStatus::Uncovered)
            .map(|(line, _)| *line)
            .collect()
    }

    pub fn partial_lines(&self) -> Vec<usize> {
        self.lines
            .iter()
            .filter(|(_, coverage)| coverage.status() == CoverageStatus::Partial)
            .map(|(line, _)| *line)
            .collect()
    }

    pub fn hits(&self, line: usize) -> u64 {
        self.lines.get(&line).map(|coverage| coverage.hits).unwrap_or(0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoverageSummary {
    pub lines_total: usize,
    pub lines_covered: usize,
    pub lines_partial: usize,
    pub lines_uncovered: usize,
    pub branches_total: usize,
    pub branches_taken: usize,
}

impl CoverageSummary {
    pub fn line_percent(&self) -> f64 {
        if self.lines_total == 0 {
            0.0
        } else {
            (self.lines_covered as f64 + self.lines_partial as f64 * 0.5) * 100.0 / self.lines_total as f64
        }
    }

    pub fn branch_percent(&self) -> f64 {
        if self.branches_total == 0 {
            0.0
        } else {
            self.branches_taken as f64 * 100.0 / self.branches_total as f64
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoverageReport {
    pub files: BTreeMap<PathBuf, FileCoverage>,
}

impl CoverageReport {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn merge(&mut self, other: CoverageReport) {
        for (path, incoming) in other.files {
            let target = self.files.entry(path).or_default();
            for (line, coverage) in incoming.lines {
                let entry = target.lines.entry(line).or_default();
                entry.hits = entry.hits.saturating_add(coverage.hits);
                for branch in coverage.branches {
                    if let Some(existing) = entry.branches.iter_mut().find(|existing| existing.branch == branch.branch) {
                        existing.taken |= branch.taken;
                    } else {
                        entry.branches.push(branch);
                    }
                }
            }
        }
    }

    pub fn normalize_paths(&mut self, root: &Path) {
        let mut normalized = BTreeMap::new();
        for (path, coverage) in std::mem::take(&mut self.files) {
            let target = if path.is_absolute() {
                path
            } else {
                root.join(path)
            };
            let entry = normalized.entry(target).or_insert_with(FileCoverage::default);
            for (line, incoming) in coverage.lines {
                let target_line = entry.lines.entry(line).or_default();
                target_line.hits = target_line.hits.saturating_add(incoming.hits);
                for branch in incoming.branches {
                    if let Some(existing) = target_line.branches.iter_mut().find(|existing| existing.branch == branch.branch) {
                        existing.taken |= branch.taken;
                    } else {
                        target_line.branches.push(branch);
                    }
                }
            }
        }
        self.files = normalized;
    }

    pub fn file(&self, path: &Path) -> Option<&FileCoverage> {
        if let Some(coverage) = self.files.get(path) {
            return Some(coverage);
        }
        let key = path.to_string_lossy().replace('\\', "/").to_lowercase();
        self.files.iter().find_map(|(candidate, coverage)| {
            (candidate.to_string_lossy().replace('\\', "/").to_lowercase() == key).then_some(coverage)
        })
    }

    pub fn status(&self, path: &Path, line: usize) -> CoverageStatus {
        self.file(path).map(|file| file.status(line)).unwrap_or(CoverageStatus::None)
    }

    pub fn summary(&self) -> CoverageSummary {
        let mut summary = CoverageSummary::default();
        for file in self.files.values() {
            for line in file.lines.values() {
                summary.lines_total += 1;
                match line.status() {
                    CoverageStatus::Covered => summary.lines_covered += 1,
                    CoverageStatus::Partial => summary.lines_partial += 1,
                    CoverageStatus::Uncovered => summary.lines_uncovered += 1,
                    CoverageStatus::None => {}
                }
                for branch in &line.branches {
                    summary.branches_total += 1;
                    if branch.taken {
                        summary.branches_taken += 1;
                    }
                }
            }
        }
        summary
    }

    pub fn uncovered(&self) -> Vec<(PathBuf, Vec<usize>)> {
        self.files
            .iter()
            .filter_map(|(path, file)| {
                let lines = file.uncovered_lines();
                if lines.is_empty() { None } else { Some((path.clone(), lines)) }
            })
            .collect()
    }

    pub fn next_uncovered_after(&self, path: &Path, line: usize) -> Option<(PathBuf, usize)> {
        for (candidate, file) in &self.files {
            if !same_file(candidate, path) {
                continue;
            }
            if let Some(next) = file.uncovered_lines().into_iter().find(|candidate| *candidate > line) {
                return Some((candidate.clone(), next));
            }
        }
        let current_key = path.to_string_lossy().to_lowercase();
        let mut passed = false;
        for (candidate, file) in &self.files {
            let key = candidate.to_string_lossy().to_lowercase();
            if same_file(candidate, path) {
                if let Some(next) = file.uncovered_lines().into_iter().find(|candidate| *candidate > line) {
                    return Some((candidate.clone(), next));
                }
                passed = true;
                continue;
            }
            if !passed && key < current_key {
                continue;
            }
            if passed || key >= current_key {
                if let Some(next) = file.uncovered_lines().first() {
                    return Some((candidate.clone(), *next));
                }
            }
        }
        for (candidate, file) in &self.files {
            if let Some(next) = file.uncovered_lines().first() {
                return Some((candidate.clone(), *next));
            }
        }
        None
    }

    pub fn parse_lcov(text: &str) -> Self {
        let mut report = Self::default();
        let mut current_file: Option<PathBuf> = None;
        let mut current = FileCoverage::default();
        let mut pending_branches: Vec<(usize, String, bool)> = Vec::new();
        let finish_file = |report: &mut CoverageReport, current_file: &mut Option<PathBuf>, current: &mut FileCoverage, pending: &mut Vec<(usize, String, bool)>| {
            for (line, branch, taken) in pending.drain(..) {
                let entry = current.lines.entry(line).or_default();
                entry.hits = entry.hits.max(0);
                entry.branches.push(BranchCoverage { branch, taken });
            }
            if let Some(path) = current_file.take() {
                let file = report.files.entry(path).or_default();
                for (line, coverage) in std::mem::take(&mut current.lines) {
                    let target = file.lines.entry(line).or_default();
                    target.hits = target.hits.saturating_add(coverage.hits);
                    target.branches.extend(coverage.branches);
                }
            }
            *current = FileCoverage::default();
        };
        for line in text.lines() {
            let line = line.trim();
            if let Some(path) = line.strip_prefix("SF:") {
                finish_file(&mut report, &mut current_file, &mut current, &mut pending_branches);
                current_file = Some(PathBuf::from(path.trim()));
            } else if let Some(rest) = line.strip_prefix("DA:") {
                let mut parts = rest.split(',');
                let line_number = parts.next().and_then(|text| text.trim().parse::<usize>().ok());
                let hits = parts.next().and_then(|text| text.trim().parse::<u64>().ok());
                if let (Some(line_number), Some(hits)) = (line_number, hits) {
                    let entry = current.lines.entry(line_number).or_default();
                    entry.hits = entry.hits.saturating_add(hits);
                }
            } else if let Some(rest) = line.strip_prefix("BRDA:") {
                let mut parts = rest.split(',');
                let line_number = parts.next().and_then(|text| text.trim().parse::<usize>().ok());
                let block = parts.next().unwrap_or("").trim();
                let branch = parts.next().unwrap_or("").trim();
                let taken_text = parts.next().unwrap_or("").trim();
                if let Some(line_number) = line_number {
                    let taken = taken_text != "-" && taken_text.parse::<u64>().map(|value| value > 0).unwrap_or(false);
                    pending_branches.push((line_number, format!("{block}:{branch}"), taken));
                }
            } else if line == "end_of_record" {
                finish_file(&mut report, &mut current_file, &mut current, &mut pending_branches);
            }
        }
        finish_file(&mut report, &mut current_file, &mut current, &mut pending_branches);
        report
    }

    pub fn parse_go_coverprofile(text: &str) -> Self {
        let mut report = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with("mode:") {
                continue;
            }
            let Some((location, rest)) = line.split_once(' ') else {
                continue;
            };
            let Some((file, span)) = location.rsplit_once(':') else {
                continue;
            };
            let Some((start, _end)) = span.split_once(',') else {
                continue;
            };
            let Some((line_text, _col)) = start.split_once('.') else {
                continue;
            };
            let Some(line_number) = line_text.parse::<usize>().ok() else {
                continue;
            };
            let mut parts = rest.split_whitespace();
            let _statements = parts.next();
            let count = parts.next().and_then(|text| text.parse::<u64>().ok()).unwrap_or(0);
            let coverage = report.files.entry(PathBuf::from(file)).or_default();
            let entry = coverage.lines.entry(line_number).or_default();
            entry.hits = entry.hits.saturating_add(count);
        }
        report
    }
}

fn same_file(left: &Path, right: &Path) -> bool {
    left.to_string_lossy().replace('\\', "/").to_lowercase()
        == right.to_string_lossy().replace('\\', "/").to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lcov_parses_lines_and_branch_heatmap_statuses() {
        let lcov = "SF:src/lib.rs\nDA:1,2\nDA:2,0\nDA:3,1\nBRDA:3,0,0,1\nBRDA:3,0,1,0\nBRDA:4,0,0,0\nBRDA:4,0,1,0\nDA:4,1\nend_of_record\n";
        let mut report = CoverageReport::parse_lcov(lcov);
        report.normalize_paths(Path::new(r"C:\proj"));
        let file = report.file(Path::new(r"C:\proj/src/lib.rs")).unwrap();
        assert_eq!(file.status(1), CoverageStatus::Covered);
        assert_eq!(file.hits(1), 2);
        assert_eq!(file.status(2), CoverageStatus::Uncovered);
        assert_eq!(file.status(3), CoverageStatus::Partial);
        assert_eq!(file.status(4), CoverageStatus::Partial);
        assert_eq!(file.uncovered_lines(), vec![2]);
        let summary = report.summary();
        assert_eq!(summary.lines_total, 4);
        assert_eq!(summary.lines_covered, 1);
        assert_eq!(summary.lines_partial, 2);
        assert_eq!(summary.lines_uncovered, 1);
        assert_eq!(summary.branches_total, 4);
        assert_eq!(summary.branches_taken, 1);
        assert_eq!(summary.branch_percent(), 25.0);
    }

    #[test]
    fn go_coverprofile_merges_blocks_and_navigation_finds_uncovered() {
        let profile = "mode: set\nexample.com/app/a.go:3.10,3.20 1 1\nexample.com/app/a.go:3.30,3.40 1 0\nexample.com/app/a.go:7.2,9.2 1 0\nexample.com/app/b.go:2.1,2.9 1 0\n";
        let mut report = CoverageReport::parse_go_coverprofile(profile);
        report.normalize_paths(Path::new(r"C:\proj"));
        let a = report.file(Path::new(r"C:\proj/example.com/app/a.go")).unwrap();
        assert_eq!(a.hits(3), 1);
        assert_eq!(a.status(3), CoverageStatus::Covered);
        assert_eq!(a.uncovered_lines(), vec![7]);
        assert_eq!(
            report.next_uncovered_after(Path::new(r"C:\proj/example.com/app/a.go"), 3),
            Some((PathBuf::from(r"C:\proj/example.com/app/a.go"), 7))
        );
        let next = report
            .next_uncovered_after(Path::new(r"C:\proj/example.com/app/a.go"), 7)
            .unwrap();
        assert_eq!(next.1, 2);
        assert!(next.0.ends_with("b.go"));

        let mut merged = report.clone();
        let mut extra = CoverageReport::parse_go_coverprofile("mode: set\nexample.com/app/a.go:7.2,9.2 1 4\n");
        extra.normalize_paths(Path::new(r"C:\proj"));
        merged.merge(extra);
        assert_eq!(merged.file(Path::new(r"C:\proj/example.com/app/a.go")).unwrap().hits(7), 4);
        assert_eq!(merged.uncovered().len(), 1);
    }
}
