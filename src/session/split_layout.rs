use crate::terminal::Direction;

/// Orientation for splitting the multi-session viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitOrientation {
    /// Side-by-side (left | right).
    Horizontal,
    /// Stacked (top / bottom).
    Vertical,
}

/// Recursive binary tree describing which sessions are currently visible on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewportNode {
    Slot {
        slot_id: String,
        session_id: String,
    },
    Split {
        orientation: SplitOrientation,
        first: Box<ViewportNode>,
        second: Box<ViewportNode>,
    },
}

/// Outcome of selecting a session in the sidebar (IDE-style split model).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectOutcome {
    /// Session was already visible in a split slot; focus moved to that slot
    /// without rebuilding the widget layout.
    FocusedExisting,
    /// Viewport structure or slot contents changed and needs a rebuild/switch.
    Changed,
}

/// Outcome of opening a session in a new split slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitOutcome {
    /// Session was already visible in a slot; focus moved there instead of
    /// duplicating its widget.
    FocusedExisting,
    /// A new split slot was created (or the initial single slot was initialized).
    Rebuilt,
}

impl ViewportNode {
    fn slot_count(&self) -> usize {
        match self {
            Self::Slot { .. } => 1,
            Self::Split { first, second, .. } => first.slot_count() + second.slot_count(),
        }
    }

    fn collect_session_ids(&self, out: &mut Vec<String>) {
        match self {
            Self::Slot { session_id, .. } => out.push(session_id.clone()),
            Self::Split { first, second, .. } => {
                first.collect_session_ids(out);
                second.collect_session_ids(out);
            }
        }
    }

    fn find_slot_by_id(&self, target_slot: &str) -> Option<&str> {
        match self {
            Self::Slot { slot_id, session_id } if slot_id == target_slot => Some(session_id),
            Self::Slot { .. } => None,
            Self::Split { first, second, .. } => first
                .find_slot_by_id(target_slot)
                .or_else(|| second.find_slot_by_id(target_slot)),
        }
    }

    fn find_slot_for_session(&self, target_session: &str) -> Option<&str> {
        match self {
            Self::Slot { slot_id, session_id } if session_id == target_session => Some(slot_id),
            Self::Slot { .. } => None,
            Self::Split { first, second, .. } => first
                .find_slot_for_session(target_session)
                .or_else(|| second.find_slot_for_session(target_session)),
        }
    }

    fn contains_slot(&self, target_slot: &str) -> bool {
        self.find_slot_by_id(target_slot).is_some()
    }

    fn first_slot_id(&self) -> &str {
        match self {
            Self::Slot { slot_id, .. } => slot_id,
            Self::Split { first, .. } => first.first_slot_id(),
        }
    }

    fn last_slot_id(&self) -> &str {
        match self {
            Self::Slot { slot_id, .. } => slot_id,
            Self::Split { second, .. } => second.last_slot_id(),
        }
    }

    fn replace_slot_session(&mut self, target_slot: &str, new_session_id: &str) -> bool {
        match self {
            Self::Slot { slot_id, session_id } if slot_id == target_slot => {
                *session_id = new_session_id.to_string();
                true
            }
            Self::Slot { .. } => false,
            Self::Split { first, second, .. } => {
                first.replace_slot_session(target_slot, new_session_id)
                    || second.replace_slot_session(target_slot, new_session_id)
            }
        }
    }

    fn split_slot(
        &mut self,
        target_slot: &str,
        orientation: SplitOrientation,
        new_slot_id: String,
        new_session_id: String,
    ) -> bool {
        match self {
            Self::Slot { slot_id, session_id } if slot_id == target_slot => {
                let old_slot = Self::Slot {
                    slot_id: std::mem::take(slot_id),
                    session_id: std::mem::take(session_id),
                };
                *self = Self::Split {
                    orientation,
                    first: Box::new(old_slot),
                    second: Box::new(Self::Slot {
                        slot_id: new_slot_id,
                        session_id: new_session_id,
                    }),
                };
                true
            }
            Self::Slot { .. } => false,
            Self::Split { first, second, .. } => {
                if first.contains_slot(target_slot) {
                    first.split_slot(target_slot, orientation, new_slot_id, new_session_id)
                } else {
                    second.split_slot(target_slot, orientation, new_slot_id, new_session_id)
                }
            }
        }
    }

    /// Remove `target_slot` from a Split node and promote its sibling.
    /// Returns the new focus slot ID.
    fn remove_slot(&mut self, target_slot: &str) -> Option<String> {
        let Self::Split { first, second, .. } = self else {
            return None;
        };

        if matches!(**first, Self::Slot { ref slot_id, .. } if slot_id == target_slot) {
            let old = std::mem::replace(
                self,
                Self::Slot {
                    slot_id: String::new(),
                    session_id: String::new(),
                },
            );
            let Self::Split { second, .. } = old else { unreachable!() };
            let next_focus = second.first_slot_id().to_string();
            *self = *second;
            return Some(next_focus);
        }

        if matches!(**second, Self::Slot { ref slot_id, .. } if slot_id == target_slot) {
            let old = std::mem::replace(
                self,
                Self::Slot {
                    slot_id: String::new(),
                    session_id: String::new(),
                },
            );
            let Self::Split { first, .. } = old else { unreachable!() };
            let next_focus = first.first_slot_id().to_string();
            *self = *first;
            return Some(next_focus);
        }

        if first.contains_slot(target_slot) {
            first.remove_slot(target_slot)
        } else if second.contains_slot(target_slot) {
            second.remove_slot(target_slot)
        } else {
            None
        }
    }

    fn find_neighbor(&self, focused_slot: &str, direction: Direction) -> Option<String> {
        let (matching_orient, toward_second) = match direction {
            Direction::Left => (SplitOrientation::Horizontal, false),
            Direction::Right => (SplitOrientation::Horizontal, true),
            Direction::Up => (SplitOrientation::Vertical, false),
            Direction::Down => (SplitOrientation::Vertical, true),
        };

        self.find_neighbor_inner(focused_slot, matching_orient, toward_second)
    }

    fn find_neighbor_inner(
        &self,
        focused_slot: &str,
        matching_orient: SplitOrientation,
        toward_second: bool,
    ) -> Option<String> {
        let Self::Split { orientation, first, second } = self else {
            return None;
        };

        if *orientation == matching_orient {
            if toward_second && first.contains_slot(focused_slot) {
                return Some(second.first_slot_id().to_string());
            }
            if !toward_second && second.contains_slot(focused_slot) {
                return Some(first.last_slot_id().to_string());
            }
        }

        if first.contains_slot(focused_slot) {
            first.find_neighbor_inner(focused_slot, matching_orient, toward_second)
        } else {
            second.find_neighbor_inner(focused_slot, matching_orient, toward_second)
        }
    }
}

/// Tracks the visible multi-session split layout and which slot currently has focus.
#[derive(Debug, Default)]
pub struct SessionSplitLayout {
    root: Option<ViewportNode>,
    focused_slot_id: Option<String>,
    next_slot_seq: u64,
}

impl SessionSplitLayout {
    pub fn new() -> Self {
        Self::default()
    }

    fn allocate_slot_id(&mut self) -> String {
        self.next_slot_seq += 1;
        format!("slot-{}", self.next_slot_seq)
    }

    pub fn root(&self) -> Option<&ViewportNode> {
        self.root.as_ref()
    }

    pub fn focused_slot_id(&self) -> Option<&str> {
        self.focused_slot_id.as_deref()
    }

    pub fn is_split(&self) -> bool {
        self.root.as_ref().is_some_and(|r| r.slot_count() > 1)
    }

    pub fn visible_session_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();
        if let Some(ref root) = self.root {
            root.collect_session_ids(&mut ids);
        }
        ids
    }

    pub fn contains_session(&self, session_id: &str) -> bool {
        self.root
            .as_ref()
            .is_some_and(|r| r.find_slot_for_session(session_id).is_some())
    }

    pub fn focused_session_id(&self) -> Option<&str> {
        let root = self.root.as_ref()?;
        let slot_id = self.focused_slot_id.as_deref()?;
        root.find_slot_by_id(slot_id)
    }

    /// Select a session (IDE split model):
    /// - If the session is already visible in a split slot, move focus to that slot.
    /// - Otherwise, display the session in the currently focused slot (preserving all other splits).
    pub fn select_session(&mut self, session_id: &str) -> SelectOutcome {
        if self.root.is_none() {
            let slot_id = self.allocate_slot_id();
            self.root = Some(ViewportNode::Slot {
                slot_id: slot_id.clone(),
                session_id: session_id.to_string(),
            });
            self.focused_slot_id = Some(slot_id);
            return SelectOutcome::Changed;
        }

        if let Some(existing_slot) = self
            .root
            .as_ref()
            .and_then(|r| r.find_slot_for_session(session_id))
            .map(String::from)
        {
            self.focused_slot_id = Some(existing_slot);
            return SelectOutcome::FocusedExisting;
        }

        let target_slot = self
            .focused_slot_id
            .clone()
            .or_else(|| self.root.as_ref().map(|r| r.first_slot_id().to_string()));

        if let (Some(root), Some(slot_id)) = (self.root.as_mut(), target_slot) {
            root.replace_slot_session(&slot_id, session_id);
            self.focused_slot_id = Some(slot_id);
        }

        SelectOutcome::Changed
    }

    /// Open `session_id` alongside the currently focused slot.
    /// If `session_id` is already visible, focuses its existing slot instead of duplicating it.
    pub fn split_with_session(
        &mut self,
        session_id: &str,
        orientation: SplitOrientation,
    ) -> SplitOutcome {
        if self.root.is_none() {
            self.select_session(session_id);
            return SplitOutcome::Rebuilt;
        }

        if let Some(existing_slot) = self
            .root
            .as_ref()
            .and_then(|r| r.find_slot_for_session(session_id))
            .map(String::from)
        {
            self.focused_slot_id = Some(existing_slot);
            return SplitOutcome::FocusedExisting;
        }

        let target_slot = self
            .focused_slot_id
            .clone()
            .unwrap_or_else(|| self.root.as_ref().unwrap().first_slot_id().to_string());

        let new_slot_id = self.allocate_slot_id();
        if let Some(root) = self.root.as_mut()
            && root.split_slot(
                &target_slot,
                orientation,
                new_slot_id.clone(),
                session_id.to_string(),
            )
        {
            self.focused_slot_id = Some(new_slot_id);
        }

        SplitOutcome::Rebuilt
    }

    /// Update focus to the slot displaying `session_id`, if visible.
    /// Returns true if the focused slot changed.
    pub fn focus_session(&mut self, session_id: &str) -> bool {
        let Some(slot_id) = self
            .root
            .as_ref()
            .and_then(|r| r.find_slot_for_session(session_id))
            .map(String::from)
        else {
            return false;
        };

        if self.focused_slot_id.as_deref() == Some(slot_id.as_str()) {
            return false;
        }

        self.focused_slot_id = Some(slot_id);
        true
    }

    /// Close a split slot without destroying its session.
    /// Returns the new focused session ID, or `None` if not currently split.
    pub fn close_slot(&mut self, slot_id: &str) -> Option<String> {
        if !self.is_split() {
            return None;
        }

        let root = self.root.as_mut()?;
        let next_slot = root.remove_slot(slot_id)?;

        if self.focused_slot_id.as_deref() == Some(slot_id)
            || !self
                .focused_slot_id
                .as_deref()
                .is_some_and(|id| self.root.as_ref().is_some_and(|r| r.contains_slot(id)))
        {
            self.focused_slot_id = Some(next_slot);
        }

        self.focused_session_id().map(String::from)
    }

    /// Close the currently focused split slot without destroying its session.
    pub fn close_focused_slot(&mut self) -> Option<String> {
        let focused = self.focused_slot_id.clone()?;
        self.close_slot(&focused)
    }

    /// Handle a session being permanently destroyed.
    /// If visible in a split, removes its slot and promotes its sibling.
    /// If it was the sole visible slot, switches to `fallback_session_id` (or clears the layout).
    pub fn remove_session(
        &mut self,
        session_id: &str,
        fallback_session_id: Option<&str>,
    ) -> Option<String> {
        let Some(slot_id) = self
            .root
            .as_ref()
            .and_then(|r| r.find_slot_for_session(session_id))
            .map(String::from)
        else {
            return self.focused_session_id().map(String::from);
        };

        if self.is_split() {
            return self.close_slot(&slot_id);
        }

        match fallback_session_id {
            Some(fallback) => {
                if let Some(root) = self.root.as_mut() {
                    root.replace_slot_session(&slot_id, fallback);
                }
                self.focused_slot_id = Some(slot_id);
                Some(fallback.to_string())
            }
            None => {
                self.root = None;
                self.focused_slot_id = None;
                None
            }
        }
    }

    /// Navigate from the focused slot to an adjacent slot in `direction`.
    /// Returns the target session ID if a neighbor exists.
    pub fn navigate(&mut self, direction: Direction) -> Option<String> {
        let root = self.root.as_ref()?;
        let focused = self.focused_slot_id.as_deref()?;
        let target_slot = root.find_neighbor(focused, direction)?;
        let target_session = root.find_slot_by_id(&target_slot)?.to_string();
        self.focused_slot_id = Some(target_slot);
        Some(target_session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_session_select_and_replace() {
        let mut layout = SessionSplitLayout::new();
        assert!(!layout.is_split());
        assert_eq!(layout.focused_session_id(), None);

        assert_eq!(layout.select_session("s1"), SelectOutcome::Changed);
        assert!(!layout.is_split());
        assert_eq!(layout.focused_session_id(), Some("s1"));
        assert_eq!(layout.visible_session_ids(), vec!["s1"]);

        // Selecting same session focuses existing without rebuild
        assert_eq!(layout.select_session("s1"), SelectOutcome::FocusedExisting);

        // Selecting another session replaces single slot
        assert_eq!(layout.select_session("s2"), SelectOutcome::Changed);
        assert_eq!(layout.focused_session_id(), Some("s2"));
        assert_eq!(layout.visible_session_ids(), vec!["s2"]);
    }

    #[test]
    fn split_ide_model_keeps_other_slots_and_avoids_duplicates() {
        let mut layout = SessionSplitLayout::new();
        layout.select_session("s1");

        // Open s2 side by side
        assert_eq!(
            layout.split_with_session("s2", SplitOrientation::Horizontal),
            SplitOutcome::Rebuilt
        );
        assert!(layout.is_split());
        assert_eq!(layout.visible_session_ids(), vec!["s1", "s2"]);
        assert_eq!(layout.focused_session_id(), Some("s2"));

        // Splitting with already-visible s1 just focuses s1 instead of duplicating
        assert_eq!(
            layout.split_with_session("s1", SplitOrientation::Horizontal),
            SplitOutcome::FocusedExisting
        );
        assert_eq!(layout.visible_session_ids(), vec!["s1", "s2"]);
        assert_eq!(layout.focused_session_id(), Some("s1"));

        // Clicking s3 in sidebar replaces the focused slot (s1), keeping s2 open
        assert_eq!(layout.select_session("s3"), SelectOutcome::Changed);
        assert_eq!(layout.visible_session_ids(), vec!["s3", "s2"]);
        assert_eq!(layout.focused_session_id(), Some("s3"));

        // Clicking already-visible s2 just focuses s2
        assert_eq!(layout.select_session("s2"), SelectOutcome::FocusedExisting);
        assert_eq!(layout.visible_session_ids(), vec!["s3", "s2"]);
        assert_eq!(layout.focused_session_id(), Some("s2"));
    }

    #[test]
    fn close_focused_slot_returns_to_single_view() {
        let mut layout = SessionSplitLayout::new();
        layout.select_session("s1");
        layout.split_with_session("s2", SplitOrientation::Vertical);

        let remaining = layout.close_focused_slot();
        assert_eq!(remaining.as_deref(), Some("s1"));
        assert!(!layout.is_split());
        assert_eq!(layout.visible_session_ids(), vec!["s1"]);

        // Closing when single slot is a no-op
        assert_eq!(layout.close_focused_slot(), None);
        assert_eq!(layout.visible_session_ids(), vec!["s1"]);
    }

    #[test]
    fn remove_destroyed_session_promotes_sibling_or_fallback() {
        let mut layout = SessionSplitLayout::new();
        layout.select_session("s1");
        layout.split_with_session("s2", SplitOrientation::Horizontal);

        // Destroying hidden s3 does not disturb split
        assert_eq!(layout.remove_session("s3", None).as_deref(), Some("s2"));
        assert_eq!(layout.visible_session_ids(), vec!["s1", "s2"]);

        // Destroying visible s2 promotes s1
        assert_eq!(layout.remove_session("s2", None).as_deref(), Some("s1"));
        assert!(!layout.is_split());
        assert_eq!(layout.visible_session_ids(), vec!["s1"]);

        // Destroying sole visible s1 falls back to s4
        assert_eq!(layout.remove_session("s1", Some("s4")).as_deref(), Some("s4"));
        assert_eq!(layout.visible_session_ids(), vec!["s4"]);

        // Destroying last session clears layout
        assert_eq!(layout.remove_session("s4", None), None);
        assert!(layout.visible_session_ids().is_empty());
    }

    #[test]
    fn directional_navigation_across_split_sessions() {
        let mut layout = SessionSplitLayout::new();
        layout.select_session("left");
        layout.split_with_session("top_right", SplitOrientation::Horizontal);
        layout.split_with_session("bottom_right", SplitOrientation::Vertical);

        // Focused on bottom_right
        assert_eq!(layout.focused_session_id(), Some("bottom_right"));

        assert_eq!(layout.navigate(Direction::Up).as_deref(), Some("top_right"));
        assert_eq!(layout.navigate(Direction::Left).as_deref(), Some("left"));
        assert_eq!(layout.navigate(Direction::Left), None);
        assert_eq!(layout.navigate(Direction::Right).as_deref(), Some("top_right"));
        assert_eq!(layout.navigate(Direction::Down).as_deref(), Some("bottom_right"));
    }
}
