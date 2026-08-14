use std::collections::BTreeMap;

use crate::target::{Safety, SizeState, Target};

/// Groups larger than this start folded.
const COLLAPSE_ABOVE: usize = 12;

/// Status of a target during and after execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Idle,
    Running,
    Done,
    Failed(String),
}

/// A row in the list: either a group heading or a target under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Header(usize),
    Target(usize),
}

pub struct Group {
    pub label: String,
    pub target_indices: Vec<usize>,
    pub collapsed: bool,
}

/// The selectable list: targets, the groups they belong to, and what is
/// currently ticked. Owns no terminal state, so it can be tested directly.
pub struct Model {
    pub targets: Vec<Target>,
    pub groups: Vec<Group>,
    pub selected: Vec<bool>,
    pub status: Vec<Status>,
    pub filter: String,
}

impl Model {
    pub fn new(targets: Vec<Target>) -> Self {
        let mut by_group: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (index, target) in targets.iter().enumerate() {
            by_group
                .entry(target.group.clone())
                .or_default()
                .push(index);
        }

        let groups = by_group
            .into_iter()
            .map(|(label, target_indices)| Group {
                // Large groups, notably DerivedData, would otherwise bury
                // everything else under hundreds of rows.
                collapsed: target_indices.len() > COLLAPSE_ABOVE,
                label,
                target_indices,
            })
            .collect();

        let selected = targets
            .iter()
            .map(|t| t.default_selected && t.safety.selectable())
            .collect();
        let status = vec![Status::Idle; targets.len()];

        Self {
            targets,
            groups,
            selected,
            status,
            filter: String::new(),
        }
    }

    /// Rows currently on screen, honouring the filter and collapsed groups.
    pub fn rows(&self) -> Vec<Row> {
        let needle = self.filter.to_lowercase();
        let mut rows = Vec::new();

        for (group_index, group) in self.groups.iter().enumerate() {
            let matching: Vec<usize> = group
                .target_indices
                .iter()
                .copied()
                .filter(|&i| self.matches(i, &needle))
                .collect();

            if matching.is_empty() {
                continue;
            }

            rows.push(Row::Header(group_index));
            if !group.collapsed {
                rows.extend(matching.into_iter().map(Row::Target));
            }
        }

        rows
    }

    fn matches(&self, index: usize, needle: &str) -> bool {
        if needle.is_empty() {
            return true;
        }
        let target = &self.targets[index];
        target.label.to_lowercase().contains(needle) || target.group.to_lowercase().contains(needle)
    }

    pub fn toggle(&mut self, row: Row) {
        match row {
            Row::Target(i) => {
                if self.targets[i].safety.selectable() {
                    self.selected[i] = !self.selected[i];
                }
            }
            Row::Header(g) => {
                let indices = self.selectable_in_group(g);
                let all_on = indices.iter().all(|&i| self.selected[i]);
                for i in indices {
                    self.selected[i] = !all_on;
                }
            }
        }
    }

    pub fn set_all_visible(&mut self, selected: bool) {
        for row in self.rows() {
            if let Row::Target(i) = row
                && self.targets[i].safety.selectable()
            {
                self.selected[i] = selected;
            }
        }
    }

    pub fn toggle_collapse(&mut self, row: Row, collapsed: bool) {
        if let Row::Header(g) = row {
            self.groups[g].collapsed = collapsed;
        }
    }

    fn selectable_in_group(&self, group: usize) -> Vec<usize> {
        let needle = self.filter.to_lowercase();
        self.groups[group]
            .target_indices
            .iter()
            .copied()
            .filter(|&i| self.targets[i].safety.selectable() && self.matches(i, &needle))
            .collect()
    }

    /// Selection state of a group, used to draw its checkbox.
    pub fn group_selection(&self, group: usize) -> (usize, usize) {
        let indices = self.selectable_in_group(group);
        let on = indices.iter().filter(|&&i| self.selected[i]).count();
        (on, indices.len())
    }

    pub fn group_bytes(&self, group: usize) -> u64 {
        self.groups[group]
            .target_indices
            .iter()
            .map(|&i| self.targets[i].size.bytes())
            .sum()
    }

    pub fn group_sizing(&self, group: usize) -> bool {
        self.groups[group]
            .target_indices
            .iter()
            .any(|&i| self.targets[i].size == SizeState::Pending)
    }

    pub fn selected_indices(&self) -> Vec<usize> {
        (0..self.targets.len())
            .filter(|&i| self.selected[i])
            .collect()
    }

    pub fn selected_bytes(&self) -> u64 {
        self.selected_indices()
            .iter()
            .map(|&i| self.targets[i].size.bytes())
            .sum()
    }

    pub fn total_bytes(&self) -> u64 {
        self.targets.iter().map(|t| t.size.bytes()).sum()
    }

    pub fn blocked_count(&self) -> usize {
        self.targets
            .iter()
            .filter(|t| matches!(t.safety, Safety::InUse(_) | Safety::OptIn(_)))
            .count()
    }

    pub fn failed_count(&self) -> usize {
        self.status
            .iter()
            .filter(|s| matches!(s, Status::Failed(_)))
            .count()
    }

    pub fn finished_count(&self) -> usize {
        self.status
            .iter()
            .filter(|s| matches!(s, Status::Done | Status::Failed(_)))
            .count()
    }

    pub fn reclaimed_bytes(&self) -> u64 {
        self.status
            .iter()
            .enumerate()
            .filter(|(_, s)| **s == Status::Done)
            .map(|(i, _)| self.targets[i].size.bytes())
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::{Action, Scope};

    fn target(group: &str, label: &str) -> Target {
        Target::new(
            group,
            label,
            format!("/tmp/{group}/{label}").into(),
            Action::Delete,
            Scope::Project,
        )
    }

    fn model() -> Model {
        Model::new(vec![
            target("app_a", "build/"),
            target("app_a", "ios/Pods"),
            target("app_b", "build/"),
        ])
    }

    #[test]
    fn folds_groups_too_large_to_read() {
        let many: Vec<Target> = (0..COLLAPSE_ABOVE + 1)
            .map(|i| target("derived", &format!("entry{i}")))
            .collect();

        let model = Model::new(many);

        assert!(model.groups[0].collapsed);
        assert_eq!(model.rows(), [Row::Header(0)]);
    }

    #[test]
    fn leaves_small_groups_open() {
        assert!(!model().groups[0].collapsed);
    }

    #[test]
    fn groups_targets_under_headers() {
        let model = model();

        assert_eq!(
            model.rows(),
            [
                Row::Header(0),
                Row::Target(0),
                Row::Target(1),
                Row::Header(1),
                Row::Target(2),
            ]
        );
    }

    #[test]
    fn collapsing_a_group_hides_its_targets_but_keeps_the_header() {
        let mut model = model();
        model.toggle_collapse(Row::Header(0), true);

        assert_eq!(
            model.rows(),
            [Row::Header(0), Row::Header(1), Row::Target(2)]
        );
    }

    #[test]
    fn toggling_a_header_selects_every_target_under_it() {
        let mut model = model();
        model.toggle(Row::Header(0));

        assert_eq!(model.selected, [true, true, false]);
        assert_eq!(model.group_selection(0), (2, 2));
    }

    #[test]
    fn toggling_a_fully_selected_header_clears_it() {
        let mut model = model();
        model.toggle(Row::Header(0));
        model.toggle(Row::Header(0));

        assert_eq!(model.selected, [false, false, false]);
    }

    #[test]
    fn refuses_to_select_a_target_that_is_in_use() {
        let mut model = Model::new(vec![
            target("sdks", "3.0.0").with_safety(Safety::InUse("pinned".into())),
        ]);

        model.toggle(Row::Target(0));

        assert_eq!(model.selected, [false], "protected targets stay unselected");
    }

    #[test]
    fn a_header_never_selects_protected_targets() {
        let mut model = Model::new(vec![
            target("sdks", "3.0.0").with_safety(Safety::InUse("pinned".into())),
            target("sdks", "3.1.0"),
        ]);

        model.toggle(Row::Header(0));

        assert_eq!(model.selected, [false, true]);
    }

    #[test]
    fn preselects_targets_that_asked_for_it() {
        let model = Model::new(vec![
            target("dd", "orphan").preselected(),
            target("dd", "live"),
        ]);

        assert_eq!(model.selected, [true, false]);
    }

    #[test]
    fn never_preselects_a_protected_target() {
        let model = Model::new(vec![
            target("x", "y")
                .preselected()
                .with_safety(Safety::OptIn("--flag")),
        ]);

        assert_eq!(model.selected, [false]);
    }

    #[test]
    fn filtering_hides_groups_with_no_match() {
        let mut model = model();
        model.filter = "pods".into();

        assert_eq!(model.rows(), [Row::Header(0), Row::Target(1)]);
    }

    #[test]
    fn select_all_only_touches_visible_rows() {
        let mut model = model();
        model.filter = "pods".into();
        model.set_all_visible(true);

        assert_eq!(model.selected, [false, true, false]);
    }

    #[test]
    fn sums_sizes_for_the_footer() {
        let mut model = model();
        model.targets[0].size = SizeState::Known(100);
        model.targets[1].size = SizeState::Known(50);
        model.selected[1] = true;

        assert_eq!(model.total_bytes(), 150);
        assert_eq!(model.selected_bytes(), 50);
        assert_eq!(model.group_bytes(0), 150);
    }

    #[test]
    fn counts_only_completed_targets_as_reclaimed() {
        let mut model = model();
        model.targets[0].size = SizeState::Known(100);
        model.targets[1].size = SizeState::Known(50);
        model.status[0] = Status::Done;
        model.status[1] = Status::Failed("nope".into());

        assert_eq!(model.reclaimed_bytes(), 100);
        assert_eq!(model.failed_count(), 1);
        assert_eq!(model.finished_count(), 2);
    }
}
