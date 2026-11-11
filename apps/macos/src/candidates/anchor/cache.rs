//! 组句内锚点缓存与传给 AppKit 前的有限几何检查。

use objc2_foundation::{NSPoint, NSRect, NSSize};

use super::AnchorSource;

const FALLBACK_LINE_HEIGHT: f64 = 16.0;

#[derive(Debug, Default)]
pub(in crate::candidates) struct AnchorCache {
    last: Option<NSRect>,
}

impl AnchorCache {
    pub(in crate::candidates) fn resolve(
        &mut self,
        caret: Option<NSRect>,
        mouse: impl FnOnce() -> NSRect,
        remembered_is_visible: bool,
    ) -> (NSRect, AnchorSource) {
        let caret = caret.filter(|anchor| finite_anchor_geometry(*anchor));
        let remembered = self
            .last
            .filter(|anchor| remembered_is_visible && finite_anchor_geometry(*anchor));
        let (anchor, source) = if let Some(caret) = caret {
            (caret, AnchorSource::Caret)
        } else if let Some(remembered) = remembered {
            (remembered, AnchorSource::Remembered)
        } else {
            let mouse = mouse();
            let anchor = if finite_anchor_geometry(mouse) {
                mouse
            } else {
                NSRect::new(NSPoint::ZERO, NSSize::new(0.0, FALLBACK_LINE_HEIGHT))
            };
            (anchor, AnchorSource::Mouse)
        };
        self.last = Some(anchor);
        (anchor, source)
    }

    pub(in crate::candidates) fn last(&self) -> Option<NSRect> {
        self.last
    }

    pub(in crate::candidates) fn clear(&mut self) {
        self.last = None;
    }
}

pub(in crate::candidates) fn finite_anchor_geometry(anchor: NSRect) -> bool {
    let values = [
        anchor.origin.x,
        anchor.origin.y,
        anchor.size.width,
        anchor.size.height,
    ];
    values.into_iter().all(f64::is_finite)
        && anchor.size.width >= 0.0
        && anchor.size.height >= 0.0
        && !(anchor.origin == NSPoint::ZERO
            && anchor.size.width == 0.0
            && anchor.size.height == 0.0)
}

pub(in crate::candidates) fn finite_anchor_size(size: NSSize) -> bool {
    size.width.is_finite() && size.height.is_finite() && size.width >= 0.0 && size.height >= 0.0
}

pub(in crate::candidates) fn mouse_anchor(point: NSPoint) -> NSRect {
    let origin = if point.x.is_finite() && point.y.is_finite() {
        point
    } else {
        NSPoint::ZERO
    };
    NSRect::new(origin, NSSize::new(0.0, FALLBACK_LINE_HEIGHT))
}

#[cfg(test)]
mod tests {
    use super::{AnchorCache, finite_anchor_geometry, mouse_anchor};
    use crate::candidates::anchor::AnchorSource;
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    fn rect(x: f64, y: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(1.0, 16.0))
    }

    #[test]
    fn missing_caret_reuses_a_visible_composition_anchor() {
        let mut cache = AnchorCache::default();
        let caret = rect(100.0, 200.0);
        assert_eq!(
            cache.resolve(Some(caret), || rect(9.0, 9.0), false).1,
            AnchorSource::Caret
        );

        let (anchor, source) = cache.resolve(None, || rect(500.0, 600.0), true);
        assert_eq!(source, AnchorSource::Remembered);
        assert_eq!(anchor.origin, caret.origin);
        assert_eq!(anchor.size, caret.size);
    }

    #[test]
    fn removed_screen_invalidates_the_remembered_anchor() {
        let mut cache = AnchorCache::default();
        cache.resolve(Some(rect(100.0, 200.0)), || rect(0.0, 0.0), false);

        let mouse = rect(20.0, 30.0);
        let (anchor, source) = cache.resolve(None, || mouse, false);
        assert_eq!(source, AnchorSource::Mouse);
        assert_eq!(anchor.origin, mouse.origin);
    }

    #[test]
    fn first_missing_caret_uses_and_remembers_the_mouse() {
        let mut cache = AnchorCache::default();
        let mouse = rect(20.0, 30.0);
        let (anchor, source) = cache.resolve(None, || mouse, false);
        assert_eq!(source, AnchorSource::Mouse);
        assert_eq!(anchor.origin, mouse.origin);

        let (again, source) = cache.resolve(None, || rect(80.0, 90.0), true);
        assert_eq!(source, AnchorSource::Remembered);
        assert_eq!(again.origin, mouse.origin);
    }

    #[test]
    fn a_new_caret_replaces_the_composition_anchor() {
        let mut cache = AnchorCache::default();
        assert_eq!(
            cache
                .resolve(Some(rect(10.0, 20.0)), || rect(0.0, 0.0), false)
                .1,
            AnchorSource::Caret
        );
        let next = rect(30.0, 40.0);
        let (anchor, source) = cache.resolve(Some(next), || rect(0.0, 0.0), true);
        assert_eq!(source, AnchorSource::Caret);
        assert_eq!(anchor.origin, next.origin);
    }

    #[test]
    fn clearing_the_cache_does_not_leak_the_old_composition_anchor() {
        let mut cache = AnchorCache::default();
        cache.resolve(Some(rect(10.0, 20.0)), || rect(0.0, 0.0), false);
        cache.clear();

        let mouse = rect(70.0, 80.0);
        let (anchor, source) = cache.resolve(None, || mouse, true);
        assert_eq!(source, AnchorSource::Mouse);
        assert_eq!(anchor.origin, mouse.origin);
    }

    #[test]
    fn mouse_fallback_is_lazy_for_caret_and_remembered_anchors() {
        let mut cache = AnchorCache::default();
        cache.resolve(
            Some(rect(10.0, 20.0)),
            || panic!("已有光标时不应读取鼠标"),
            false,
        );

        let (anchor, source) = cache.resolve(None, || panic!("有效缓存时不应读取鼠标"), true);
        assert_eq!(source, AnchorSource::Remembered);
        assert_eq!(anchor.origin, NSPoint::new(10.0, 20.0));
    }

    #[test]
    fn non_finite_and_negative_geometry_is_rejected() {
        for invalid in [
            NSRect::new(NSPoint::new(f64::NAN, 0.0), NSSize::new(1.0, 16.0)),
            NSRect::new(NSPoint::new(0.0, f64::INFINITY), NSSize::new(1.0, 16.0)),
            NSRect::new(NSPoint::ZERO, NSSize::new(-1.0, 16.0)),
            NSRect::new(NSPoint::ZERO, NSSize::new(1.0, -16.0)),
        ] {
            assert!(!finite_anchor_geometry(invalid));
        }
        assert!(finite_anchor_geometry(mouse_anchor(NSPoint::new(
            f64::NAN,
            20.0
        ))));
    }
}
