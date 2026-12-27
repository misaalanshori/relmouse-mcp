//! All structural, DAG, verify-before-button, state-machine, and timing invariants.

use std::collections::{BTreeSet, HashMap, VecDeque};

use crate::backend::{KeyCode, MouseButton};

use super::{Action, ButtonMode, ValidationError, ValidationErrorCode};

/// Maximum actions allowed in a single `act` call.
pub const MAX_ACTIONS: usize = 24;
/// Maximum compiled timeline span in milliseconds.
pub const MAX_TIMELINE_MS: u64 = 8_000;
/// Maximum absolute `(dx, dy)` delta in image pixels.
pub const MAX_MOUSE_DELTA: i32 = 4_000;
/// Maximum scroll delta magnitude in wheel notches.
pub const MAX_SCROLL_DELTA: i32 = 15;
/// Maximum explicit `start_ms` offset in milliseconds.
pub const MAX_START_MS: u64 = 8_000;
/// Maximum explicit `delay_ms` offset in milliseconds.
pub const MAX_DELAY_MS: u64 = 3_000;
/// Minimum allowed key `duration_ms`.
pub const MIN_KEY_DURATION_MS: u64 = 30;
/// Maximum allowed key `duration_ms`.
pub const MAX_KEY_DURATION_MS: u64 = 5_000;

/// Validated dependency graph metadata produced before trajectory sampling.
#[derive(Debug, Clone)]
pub(crate) struct ValidatedDag {
    pub dep_idx: Vec<Option<usize>>,
    pub topo_order: Vec<usize>,
}

/// Resolved execution interval for a single action (in microseconds).
#[derive(Debug, Clone, Copy)]
pub(crate) struct ActionInterval {
    pub action_idx: usize,
    pub start_us: u64,
    pub end_us: u64,
}

/// Validates structural rules, field bounds, ID syntax, and the `after` DAG.
///
/// # Errors
/// Returns [`ValidationError`] on the first violated invariant.
pub(crate) fn validate_structure_and_dag(
    actions: &[Action],
    soft_rule: bool,
) -> Result<ValidatedDag, ValidationError> {
    if actions.is_empty() || actions.len() > MAX_ACTIONS {
        return Err(ValidationError::new(
            ValidationErrorCode::InvalidBounds,
            format!(
                "actions length {} outside [1, {MAX_ACTIONS}]",
                actions.len()
            ),
            "provide between 1 and 24 actions per act call",
        ));
    }

    let mut id_to_idx = HashMap::with_capacity(actions.len());
    for (idx, action) in actions.iter().enumerate() {
        validate_bounds(action, idx)?;

        if let Some(id) = action.id() {
            if !is_valid_id(id) {
                return Err(ValidationError::new(
                    ValidationErrorCode::InvalidBounds,
                    format!("action[{idx}] id '{id}' violates pattern ^[a-zA-Z0-9_-]{{1,32}}$"),
                    "use 1-32 ASCII alphanumeric, underscore, or hyphen characters",
                ));
            }
            if id_to_idx.insert(id.to_string(), idx).is_some() {
                return Err(ValidationError::new(
                    ValidationErrorCode::DuplicateId,
                    format!("duplicate action id '{id}'"),
                    "ensure every action id in the array is unique",
                ));
            }
        }

        if action.start_ms().is_some() && action.after().is_some() {
            return Err(ValidationError::new(
                ValidationErrorCode::ConflictingTiming,
                format!("action[{idx}] specifies both start_ms and after"),
                "use either start_ms or after (with optional delay_ms), never both",
            ));
        }
    }

    let n = actions.len();
    let mut dep_idx = vec![None; n];
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut in_degree = vec![0usize; n];

    for (idx, action) in actions.iter().enumerate() {
        if let Some(after_id) = action.after() {
            let Some(&parent) = id_to_idx.get(after_id) else {
                return Err(ValidationError::new(
                    ValidationErrorCode::UnknownDependency,
                    format!("action[{idx}] references unknown after id '{after_id}'"),
                    "set after to the id of another action in the same actions array",
                ));
            };
            if parent == idx {
                return Err(ValidationError::new(
                    ValidationErrorCode::CyclicDependency,
                    format!("action[{idx}] depends on itself ('{after_id}')"),
                    "remove self-referencing after dependency",
                ));
            }
            dep_idx[idx] = Some(parent);
            children[parent].push(idx);
            in_degree[idx] += 1;
        }
    }

    // Kahn's topological sort for cycle detection.
    let mut queue: VecDeque<usize> = in_degree
        .iter()
        .enumerate()
        .filter_map(|(i, &d)| (d == 0).then_some(i))
        .collect();
    let mut topo_order = Vec::with_capacity(n);
    while let Some(u) = queue.pop_front() {
        topo_order.push(u);
        for &v in &children[u] {
            in_degree[v] -= 1;
            if in_degree[v] == 0 {
                queue.push_back(v);
            }
        }
    }
    if topo_order.len() != n {
        return Err(ValidationError::new(
            ValidationErrorCode::CyclicDependency,
            "dependency graph contains a cycle",
            "break the circular after reference chain",
        ));
    }

    // Transitive "depends on a mouse_move" check (Invariant 1).
    let mut after_move = vec![false; n];
    for &idx in &topo_order {
        if let Some(parent) = dep_idx[idx] {
            let parent_is_move = matches!(actions[parent], Action::MouseMove { .. });
            after_move[idx] = parent_is_move || after_move[parent];
        }
        if !soft_rule && matches!(actions[idx], Action::MouseButton { .. }) && after_move[idx] {
            return Err(ValidationError::new(
                ValidationErrorCode::ButtonAfterMove,
                format!("action[{idx}] is a mouse_button chained after a mouse_move"),
                "split into two turns: send mouse_move, call observe to verify hover, then send mouse_button",
            ));
        }
    }

    Ok(ValidatedDag {
        dep_idx,
        topo_order,
    })
}

/// Validates resolved microsecond intervals against Invariants 1, 2, 3, 5, and 6.
///
/// # Errors
/// Returns [`ValidationError`] if any invariant is violated.
pub(crate) fn validate_resolved_intervals(
    actions: &[Action],
    intervals: &[ActionInterval],
    initial_held: &[MouseButton],
    soft_rule: bool,
) -> Result<Vec<MouseButton>, ValidationError> {
    let max_end_us = intervals.iter().map(|iv| iv.end_us).max().unwrap_or(0);
    if max_end_us > MAX_TIMELINE_MS * 1_000 {
        return Err(ValidationError::new(
            ValidationErrorCode::DurationExceeded,
            format!(
                "compiled timeline duration {} ms exceeds {MAX_TIMELINE_MS} ms ceiling",
                max_end_us.div_ceil(1_000)
            ),
            "split the sequence into shorter act calls (<= 8000 ms)",
        ));
    }

    // Invariant 1: No mouse_button may start at/after or finish after any mouse_move start.
    let min_move_start_us = intervals
        .iter()
        .filter(|iv| matches!(actions[iv.action_idx], Action::MouseMove { .. }))
        .map(|iv| iv.start_us)
        .min();

    if !soft_rule && let Some(move_start) = min_move_start_us {
        for iv in intervals {
            if matches!(actions[iv.action_idx], Action::MouseButton { .. })
                && (iv.start_us >= move_start || iv.end_us > move_start)
            {
                return Err(ValidationError::new(
                    ValidationErrorCode::ButtonAfterMove,
                    format!(
                        "mouse_button action[{}] ({}..{} us) overlaps or follows mouse_move starting at {} us",
                        iv.action_idx, iv.start_us, iv.end_us, move_start
                    ),
                    "send mouse_move first, call observe to verify cursor position, then issue mouse_button in the next act call",
                ));
            }
        }
    }

    // Invariant 3: No overlapping mouse_move intervals.
    let mut move_ivs: Vec<ActionInterval> = intervals
        .iter()
        .copied()
        .filter(|iv| matches!(actions[iv.action_idx], Action::MouseMove { .. }))
        .collect();
    move_ivs.sort_by_key(|iv| (iv.start_us, iv.end_us));
    for pair in move_ivs.windows(2) {
        if pair[1].start_us < pair[0].end_us {
            return Err(ValidationError::new(
                ValidationErrorCode::OverlappingMove,
                format!(
                    "mouse_move action[{}] overlaps mouse_move action[{}]",
                    pair[0].action_idx, pair[1].action_idx
                ),
                "chain sequential mouse_move actions using after or non-overlapping start_ms",
            ));
        }
    }

    // Invariant 5: No overlapping same-key intervals.
    let mut keys_by_code: HashMap<KeyCode, Vec<ActionInterval>> = HashMap::new();
    for iv in intervals {
        if let Action::Key { key, .. } = actions[iv.action_idx] {
            keys_by_code.entry(key).or_default().push(*iv);
        }
    }
    for (key, mut list) in keys_by_code {
        list.sort_by_key(|iv| (iv.start_us, iv.end_us));
        for pair in list.windows(2) {
            if pair[1].start_us < pair[0].end_us {
                return Err(ValidationError::new(
                    ValidationErrorCode::OverlappingKey,
                    format!("overlapping key actions for {key:?}"),
                    "separate identical key presses so the first releases before the next begins",
                ));
            }
        }
    }

    // Invariant 2: Chronological button state-machine simulation.
    let mut held: BTreeSet<MouseButton> = initial_held.iter().copied().collect();
    let mut btn_ivs: Vec<ActionInterval> = intervals
        .iter()
        .copied()
        .filter(|iv| matches!(actions[iv.action_idx], Action::MouseButton { .. }))
        .collect();
    btn_ivs.sort_by_key(|iv| (iv.start_us, iv.action_idx));

    for iv in btn_ivs {
        let Action::MouseButton { button, mode, .. } = actions[iv.action_idx] else {
            continue;
        };
        match mode {
            ButtonMode::Down => {
                if !held.insert(button) {
                    return Err(ValidationError::new(
                        ValidationErrorCode::InvalidButtonState,
                        format!("button {button:?} is already held when issuing down"),
                        "release the held button with mode 'up' before pressing 'down' again",
                    ));
                }
            }
            ButtonMode::Up => {
                if !held.remove(&button) {
                    return Err(ValidationError::new(
                        ValidationErrorCode::InvalidButtonState,
                        format!("button {button:?} is not held when issuing up"),
                        "only issue 'up' when observe shows the button in held_buttons",
                    ));
                }
            }
            ButtonMode::Click => {
                if held.contains(&button) {
                    return Err(ValidationError::new(
                        ValidationErrorCode::InvalidButtonState,
                        format!("button {button:?} is currently held when issuing click"),
                        "release the held button with mode 'up' before issuing 'click'",
                    ));
                }
            }
        }
    }

    Ok(held.into_iter().collect())
}

fn validate_bounds(action: &Action, idx: usize) -> Result<(), ValidationError> {
    if let Some(s) = action.start_ms()
        && s > MAX_START_MS
    {
        return Err(ValidationError::new(
            ValidationErrorCode::InvalidBounds,
            format!("action[{idx}] start_ms {s} exceeds {MAX_START_MS}"),
            "keep start_ms within [0, 8000]",
        ));
    }
    if let Some(d) = action.delay_ms()
        && d > MAX_DELAY_MS
    {
        return Err(ValidationError::new(
            ValidationErrorCode::InvalidBounds,
            format!("action[{idx}] delay_ms {d} exceeds {MAX_DELAY_MS}"),
            "keep delay_ms within [0, 3000]",
        ));
    }

    match action {
        Action::MouseMove { dx, dy, .. } => {
            if !(-MAX_MOUSE_DELTA..=MAX_MOUSE_DELTA).contains(dx)
                || !(-MAX_MOUSE_DELTA..=MAX_MOUSE_DELTA).contains(dy)
            {
                return Err(ValidationError::new(
                    ValidationErrorCode::InvalidBounds,
                    format!(
                        "action[{idx}] mouse delta ({dx}, {dy}) outside [-{MAX_MOUSE_DELTA}, {MAX_MOUSE_DELTA}]"
                    ),
                    "split large sweeps into smaller moves within [-4000, 4000]",
                ));
            }
        }
        Action::MouseScroll { delta, .. } => {
            if *delta == 0 || !(-MAX_SCROLL_DELTA..=MAX_SCROLL_DELTA).contains(delta) {
                return Err(ValidationError::new(
                    ValidationErrorCode::InvalidBounds,
                    format!(
                        "action[{idx}] scroll delta {delta} outside [-{MAX_SCROLL_DELTA}, {MAX_SCROLL_DELTA}] \\ {{0}}"
                    ),
                    "use a non-zero integer delta in [-15, 15]",
                ));
            }
        }
        Action::Key {
            duration_ms: Some(dur),
            ..
        } => {
            if !(MIN_KEY_DURATION_MS..=MAX_KEY_DURATION_MS).contains(dur) {
                return Err(ValidationError::new(
                    ValidationErrorCode::InvalidBounds,
                    format!(
                        "action[{idx}] key duration_ms {dur} outside [{MIN_KEY_DURATION_MS}, {MAX_KEY_DURATION_MS}]"
                    ),
                    "keep duration_ms within [30, 5000] or omit for a default tap",
                ));
            }
        }
        Action::MouseButton { .. }
        | Action::Key {
            duration_ms: None, ..
        } => {}
    }

    Ok(())
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
