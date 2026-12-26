use std::cmp::Ordering;

use crate::config::schema::SortMode;
use crate::core::errors::JtpError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackItem {
    pub id: String,
    pub w: u32,
    pub h: u32,
}

/// Frames that must land on the same page: one animation, or a single standalone sprite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackUnit {
    pub id: String,
    /// Tried in order; pass them pre-sorted, largest first.
    pub items: Vec<PackItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackSettings {
    pub max_width: u32,
    pub max_height: u32,
    /// Transparent gap between sprites.
    pub padding: u32,
    /// Edge replication around each sprite.
    pub extrude: u32,
    pub allow_rotation: bool,
    pub max_pages: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackedItem {
    pub id: String,
    pub page: usize,
    /// Sprite rect without extrude and padding, rotation already applied.
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub rotated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackedPage {
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackOutcome {
    pub items: Vec<PackedItem>,
    pub pages: Vec<PackedPage>,
}

/// Multi-page MaxRects packing with the BSSF (best short side fit) heuristic.
///
/// Units are never split between pages: one that does not fit into the remaining space is retried
/// on the next page. The input order is fixed by the caller, which keeps the output deterministic.
pub fn pack_units(units: &[PackUnit], settings: PackSettings) -> Result<PackOutcome, JtpError> {
    let PackSettings {
        max_width,
        max_height,
        padding,
        extrude,
        allow_rotation,
        max_pages,
    } = settings;
    let margin = extrude * 2 + padding;

    let mut bins: Vec<MaxRectsBin> = Vec::new();
    let mut placed: Vec<PackedItem> = Vec::new();
    let mut pending: Vec<&PackUnit> = units.iter().collect();

    while !pending.is_empty() {
        if bins.len() as u32 >= max_pages {
            return Err(JtpError::pack_with_hint(
                format!(
                    "Content does not fit: page limit of {max_pages} reached ({} and {} more)",
                    pending[0].id,
                    pending.len() - 1
                ),
                "Increase atlas.maxPages or atlas.maxWidth/maxHeight.",
            ));
        }

        let page_index = bins.len();
        let mut bin = MaxRectsBin::new(max_width, max_height);
        let mut rest = Vec::new();

        for unit in &pending {
            let snapshot = bin.snapshot();
            let mut unit_placements = Vec::new();
            let mut fits = true;

            for item in &unit.items {
                let (slot_w, slot_h) = (item.w + margin, item.h + margin);
                let fits_as_is = slot_w <= max_width && slot_h <= max_height;
                let fits_rotated = allow_rotation && slot_h <= max_width && slot_w <= max_height;
                if !fits_as_is && !fits_rotated {
                    return Err(JtpError::pack_with_hint(
                        format!(
                            "Sprite \"{}\" ({}x{}) does not fit into {max_width}x{max_height}",
                            item.id, item.w, item.h
                        ),
                        if allow_rotation {
                            "Increase atlas.maxWidth/maxHeight."
                        } else {
                            "Increase atlas.maxWidth/maxHeight or enable atlas.allowRotation."
                        },
                    ));
                }

                let Some(slot) = bin.insert(slot_w, slot_h, allow_rotation) else {
                    fits = false;
                    break;
                };
                let (w, h) = if slot.rotated {
                    (item.h, item.w)
                } else {
                    (item.w, item.h)
                };
                unit_placements.push(PackedItem {
                    id: item.id.clone(),
                    page: page_index,
                    x: slot.x + extrude,
                    y: slot.y + extrude,
                    w,
                    h,
                    rotated: slot.rotated,
                });
            }

            if fits {
                placed.extend(unit_placements);
            } else {
                bin.restore(snapshot);
                rest.push(*unit);
            }
        }

        if bin.placed_count == 0 {
            let unit = pending[0];
            let label = unit
                .id
                .strip_prefix("animation:")
                .or_else(|| unit.id.strip_prefix("sprite:"))
                .unwrap_or(&unit.id);
            return Err(if unit.items.len() > 1 {
                JtpError::pack_with_hint(
                    format!(
                        "Animation \"{label}\" ({} frames) does not fit onto a single page",
                        unit.items.len()
                    ),
                    "Increase atlas.maxWidth/maxHeight, or set animations.auto = false.",
                )
            } else {
                JtpError::pack_with_hint(
                    format!("Cannot place \"{label}\" on an empty page"),
                    "Check atlas.maxWidth/maxHeight and atlas.padding.",
                )
            });
        }

        bins.push(bin);
        pending = rest;
    }

    let pages = (0..bins.len())
        .map(|page_index| {
            let on_page = placed.iter().filter(|item| item.page == page_index);
            PackedPage {
                w: on_page
                    .clone()
                    .map(|item| item.x + item.w + extrude)
                    .max()
                    .unwrap_or(1),
                h: on_page
                    .map(|item| item.y + item.h + extrude)
                    .max()
                    .unwrap_or(1),
            }
        })
        .collect();

    Ok(PackOutcome {
        items: placed,
        pages,
    })
}

/// Every item is its own unit.
pub fn pack_items(items: &[PackItem], settings: PackSettings) -> Result<PackOutcome, JtpError> {
    let units = items
        .iter()
        .map(|item| PackUnit {
            id: item.id.clone(),
            items: vec![item.clone()],
        })
        .collect::<Vec<_>>();
    pack_units(&units, settings)
}

/// Sorts by size, largest first, with the name as the tie-breaker.
pub fn sort_by_size<T>(
    items: Vec<T>,
    mode: SortMode,
    name: impl Fn(&T) -> &str,
    size: impl Fn(&T) -> (u32, u32),
) -> Vec<T> {
    let mut sorted = items;
    sorted.sort_by(|a, b| {
        let (aw, ah) = size(a);
        let (bw, bh) = size(b);
        let diff: i64 = match mode {
            SortMode::AreaDesc => {
                let diff = i64::from(bw) * i64::from(bh) - i64::from(aw) * i64::from(ah);
                if diff == 0 {
                    i64::from(bw.max(bh)) - i64::from(aw.max(ah))
                } else {
                    diff
                }
            }
            SortMode::HeightDesc => {
                let diff = i64::from(bh) - i64::from(ah);
                if diff == 0 {
                    i64::from(bw) - i64::from(aw)
                } else {
                    diff
                }
            }
            SortMode::WidthDesc => {
                let diff = i64::from(bw) - i64::from(aw);
                if diff == 0 {
                    i64::from(bh) - i64::from(ah)
                } else {
                    diff
                }
            }
            SortMode::Name => 0,
        };
        if diff != 0 {
            return if diff < 0 {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        name(a).cmp(name(b))
    });
    sorted
}

struct Slot {
    x: u32,
    y: u32,
    rotated: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FreeRect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl FreeRect {
    fn right(&self) -> u32 {
        self.x + self.w
    }

    fn bottom(&self) -> u32 {
        self.y + self.h
    }
}

/// MaxRects bin with free-rectangle splitting and pruning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaxRectsBin {
    free: Vec<FreeRect>,
    placed_count: usize,
}

type Snapshot = (Vec<FreeRect>, usize);

impl MaxRectsBin {
    fn new(width: u32, height: u32) -> Self {
        Self {
            free: vec![FreeRect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            }],
            placed_count: 0,
        }
    }

    fn snapshot(&self) -> Snapshot {
        (self.free.clone(), self.placed_count)
    }

    fn restore(&mut self, snapshot: Snapshot) {
        self.free = snapshot.0;
        self.placed_count = snapshot.1;
    }

    fn insert(&mut self, slot_w: u32, slot_h: u32, allow_rotation: bool) -> Option<Slot> {
        struct Candidate {
            rect: FreeRect,
            w: u32,
            h: u32,
            rotated: bool,
            short: u32,
            long: u32,
        }

        let mut best: Option<Candidate> = None;
        let consider = |rect: &FreeRect,
                        w: u32,
                        h: u32,
                        rotated: bool,
                        best: &mut Option<Candidate>| {
            if rect.w < w || rect.h < h {
                return;
            }
            let leftover_w = rect.w - w;
            let leftover_h = rect.h - h;
            let (short, long) = (leftover_w.min(leftover_h), leftover_w.max(leftover_h));
            let better = match best {
                None => true,
                Some(best) => {
                    short < best.short
                        || (short == best.short && long < best.long)
                        || (short == best.short && long == best.long && best.rotated && !rotated)
                }
            };
            if better {
                *best = Some(Candidate {
                    rect: *rect,
                    w,
                    h,
                    rotated,
                    short,
                    long,
                });
            }
        };
        for rect in &self.free {
            consider(rect, slot_w, slot_h, false, &mut best);
            if allow_rotation && slot_w != slot_h {
                consider(rect, slot_h, slot_w, true, &mut best);
            }
        }

        let best = best?;
        let used = FreeRect {
            x: best.rect.x,
            y: best.rect.y,
            w: best.w,
            h: best.h,
        };
        self.free = self.split_free(used);
        self.prune();
        self.placed_count += 1;
        Some(Slot {
            x: used.x,
            y: used.y,
            rotated: best.rotated,
        })
    }

    fn split_free(&self, used: FreeRect) -> Vec<FreeRect> {
        let mut next = Vec::new();
        for rect in &self.free {
            if !intersects(rect, &used) {
                next.push(*rect);
                continue;
            }
            if rect.x < used.x {
                next.push(FreeRect {
                    x: rect.x,
                    y: rect.y,
                    w: used.x - rect.x,
                    h: rect.h,
                });
            }
            if rect.right() > used.right() {
                next.push(FreeRect {
                    x: used.right(),
                    y: rect.y,
                    w: rect.right() - used.right(),
                    h: rect.h,
                });
            }
            if rect.y < used.y {
                next.push(FreeRect {
                    x: rect.x,
                    y: rect.y,
                    w: rect.w,
                    h: used.y - rect.y,
                });
            }
            if rect.bottom() > used.bottom() {
                next.push(FreeRect {
                    x: rect.x,
                    y: used.bottom(),
                    w: rect.w,
                    h: rect.bottom() - used.bottom(),
                });
            }
        }
        next.into_iter()
            .filter(|rect| rect.w > 0 && rect.h > 0)
            .collect()
    }

    /// Drops free rects fully contained in another free rect.
    fn prune(&mut self) {
        let free = self.free.clone();
        self.free = free
            .iter()
            .enumerate()
            .filter(|(i, a)| {
                !free
                    .iter()
                    .enumerate()
                    .any(|(j, b)| j != *i && contains(b, a) && !(contains(a, b) && j > *i))
            })
            .map(|(_, rect)| *rect)
            .collect();
    }
}

fn intersects(a: &FreeRect, b: &FreeRect) -> bool {
    a.x < b.right() && a.right() > b.x && a.y < b.bottom() && a.bottom() > b.y
}

fn contains(outer: &FreeRect, inner: &FreeRect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::errors::ErrorKind;

    const SETTINGS: PackSettings = PackSettings {
        max_width: 128,
        max_height: 128,
        padding: 2,
        extrude: 1,
        allow_rotation: false,
        max_pages: 8,
    };

    fn random_items(count: usize, seed: u64) -> Vec<PackItem> {
        let mut state = seed;
        (0..count)
            .map(|index| {
                let mut rand = || {
                    state = (state.wrapping_mul(1664525).wrapping_add(1013904223)) % 4294967296;
                    state as f64 / 4294967296.0
                };
                PackItem {
                    id: format!("item-{index}"),
                    w: 4 + (rand() * 30.0) as u32,
                    h: 4 + (rand() * 30.0) as u32,
                }
            })
            .collect()
    }

    #[test]
    fn keeps_every_rect_inside_its_page_and_never_overlaps() {
        for seed in 1..=25 {
            let sorted = sort_by_size(
                random_items(40, seed),
                SortMode::AreaDesc,
                |item| &item.id,
                |item| (item.w, item.h),
            );
            let result = pack_items(&sorted, SETTINGS).expect("packs");
            for item in &result.items {
                let page = &result.pages[item.page];
                assert!(
                    item.x + item.w + SETTINGS.extrude <= page.w + SETTINGS.padding,
                    "seed {seed}"
                );
                assert!(
                    item.y + item.h + SETTINGS.extrude <= page.h + SETTINGS.padding,
                    "seed {seed}"
                );
            }
            for (i, a) in result.items.iter().enumerate() {
                for b in &result.items[i + 1..] {
                    if a.page != b.page {
                        continue;
                    }
                    let gap = SETTINGS.padding;
                    let overlap = a.x < b.x + b.w + gap
                        && a.x + a.w + gap > b.x
                        && a.y < b.y + b.h + gap
                        && a.y + a.h + gap > b.y;
                    assert!(!overlap, "seed {seed}");
                }
            }
        }
    }

    #[test]
    fn is_deterministic() {
        let items = random_items(30, 7);
        assert_eq!(pack_items(&items, SETTINGS), pack_items(&items, SETTINGS));
    }

    #[test]
    fn opens_additional_pages_when_needed() {
        let items = (0..20)
            .map(|index| PackItem {
                id: format!("big-{index}"),
                w: 60,
                h: 60,
            })
            .collect::<Vec<_>>();
        let result = pack_items(&items, SETTINGS).expect("packs");
        assert!(result.pages.len() > 1);
        assert_eq!(result.items.len(), 20);
    }

    #[test]
    fn never_splits_a_unit_between_pages() {
        let unit = |id: &str| PackUnit {
            id: id.to_string(),
            items: (0..3)
                .map(|index| PackItem {
                    id: format!("{id}-{index}"),
                    w: 20,
                    h: 20,
                })
                .collect(),
        };
        // A 64x64 page holds exactly four 24x24 slots, so unit b has to move to the next page.
        let result = pack_units(
            &[unit("a"), unit("b")],
            PackSettings {
                max_width: 64,
                max_height: 64,
                ..SETTINGS
            },
        )
        .expect("packs");
        let page_of = |id: &str| {
            result
                .items
                .iter()
                .find(|item| item.id == id)
                .expect("placed")
                .page
        };
        assert_eq!(page_of("a-0"), page_of("a-2"));
        assert_eq!(page_of("b-0"), page_of("b-2"));
        assert_eq!(result.pages.len(), 2);
    }

    #[test]
    fn rejects_sprites_larger_than_a_page() {
        let error = pack_items(
            &[PackItem {
                id: "huge".to_string(),
                w: 500,
                h: 20,
            }],
            SETTINGS,
        )
        .unwrap_err();
        assert_eq!(error.kind, ErrorKind::Pack);
        assert_eq!(
            error.message,
            "Sprite \"huge\" (500x20) does not fit into 128x128"
        );
    }

    #[test]
    fn respects_the_page_limit() {
        let items = (0..10)
            .map(|index| PackItem {
                id: format!("x-{index}"),
                w: 60,
                h: 60,
            })
            .collect::<Vec<_>>();
        let error = pack_items(
            &items,
            PackSettings {
                max_pages: 1,
                ..SETTINGS
            },
        )
        .unwrap_err();
        assert!(
            error
                .message
                .starts_with("Content does not fit: page limit of 1 reached")
        );
    }

    #[test]
    fn rotation_is_only_used_when_allowed() {
        let items = [PackItem {
            id: "wide".to_string(),
            w: 100,
            h: 20,
        }];
        let upright = pack_items(
            &items,
            PackSettings {
                max_height: 64,
                ..SETTINGS
            },
        )
        .expect("packs")
        .items
        .remove(0);
        assert_eq!((upright.rotated, upright.w), (false, 100));
        let rotated = pack_items(
            &items,
            PackSettings {
                max_width: 32,
                max_height: 128,
                allow_rotation: true,
                ..SETTINGS
            },
        )
        .expect("packs")
        .items;
        assert_eq!(
            (rotated[0].rotated, rotated[0].w, rotated[0].h),
            (true, 20, 100)
        );
    }

    #[test]
    fn sort_is_deterministic() {
        fn by_name(item: &(String, u32, u32)) -> &str {
            item.0.as_str()
        }
        fn by_size(item: &(String, u32, u32)) -> (u32, u32) {
            (item.1, item.2)
        }
        let items = vec![
            ("b".to_string(), 10, 10),
            ("a".to_string(), 10, 10),
            ("c".to_string(), 20, 5),
        ];
        let area: Vec<String> = sort_by_size(items.clone(), SortMode::AreaDesc, by_name, by_size)
            .into_iter()
            .map(|item| item.0)
            .collect();
        assert_eq!(area, ["c", "a", "b"]);
        let name: Vec<String> = sort_by_size(items, SortMode::Name, by_name, by_size)
            .into_iter()
            .map(|item| item.0)
            .collect();
        assert_eq!(name, ["a", "b", "c"]);
    }
}
