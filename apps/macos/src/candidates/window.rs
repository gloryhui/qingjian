//! 候选窗口：非激活的浮动 NSPanel，跟随光标，内容由 [`CandidateView`] 绘制。

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSBackingStoreType, NSColor, NSEvent, NSPanel, NSScreen,
    NSWindowCollectionBehavior, NSWindowLevel, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use qingjian_platform::{CandidateRenderer, LayoutMode, ThemeMode};

use super::anchor::{AnchorCache, finite_anchor_geometry, finite_anchor_size, mouse_anchor};
use super::frame::Frame;
use super::theme::Theme;
use super::view::CandidateView;

/// `kCGPopUpMenuWindowLevel`：浮在普通窗口和浮动面板之上，与系统输入法候选框同级。
const POPUP_MENU_LEVEL: NSWindowLevel = 101;

/// Snipaste 的截图选区覆盖层在 `kCGOverlayWindowLevel`（102）；候选面板需高一层才能显示在标注框上方。
const SNIPASTE_CANDIDATE_LEVEL: NSWindowLevel = 103;
const SNIPASTE_BUNDLE_ID: &str = "com.Snipaste";

/// 候选窗口与光标行之间的间隙。
const CARET_GAP: f64 = 4.0;

pub struct CandidateWindow {
    /// 面板本体。不在当前 Space 时会整个换新（见 [`Self::order_front_on_active_space`]）。
    panel: Retained<NSPanel>,

    /// 内容视图；换面板时搬过去。
    view: Retained<CandidateView>,

    /// 当前外观（跟随系统时为 `None`）；换面板时要重设。
    appearance: Option<Retained<NSAppearance>>,

    /// 当前面板层级；换 Space 重建面板时需保留。
    panel_level: NSWindowLevel,

    /// 当前组句用过的光标锚点；应用暂时量不到光标时沿用，避免候选窗追着鼠标跑。
    anchor_cache: AnchorCache,

    /// 用来取屏幕尺寸。
    mtm: MainThreadMarker,
}

impl CandidateWindow {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let view = CandidateView::new(mtm, Theme::system_default());
        let panel = build_panel(mtm, &view, POPUP_MENU_LEVEL);
        Self {
            panel,
            view,
            appearance: None,
            panel_level: POPUP_MENU_LEVEL,
            anchor_cache: AnchorCache::default(),
            mtm,
        }
    }

    /// 显示一帧。`anchor` 是光标行的屏幕矩形，窗口贴在它下方，放不下就放上方。
    pub fn show(&mut self, frame: Frame, anchor: NSRect, application: Option<&str>) {
        self.panel_level = if application == Some(SNIPASTE_BUNDLE_ID) {
            SNIPASTE_CANDIDATE_LEVEL
        } else {
            POPUP_MENU_LEVEL
        };
        self.panel.setLevel(self.panel_level);
        if frame.is_empty() {
            self.hide();
            return;
        }
        let caret = self.known_anchor(anchor);
        let remembered_is_visible = self
            .anchor_cache
            .last()
            .is_some_and(|anchor| self.known_anchor(anchor).is_some());
        let mouse = || mouse_anchor(NSEvent::mouseLocation());
        let (anchor, source) = self
            .anchor_cache
            .resolve(caret, mouse, remembered_is_visible);
        tracing::trace!(?anchor, ?source, "候选窗口锚点");
        let size = self.view.set_frame(&frame);
        if !finite_anchor_size(size) {
            tracing::warn!(?size, "候选窗口尺寸不是有限值，放弃本帧");
            return;
        }
        let origin = self.place(size, anchor);
        let target = NSRect::new(origin, size);
        if !finite_anchor_geometry(target) {
            tracing::warn!(?anchor, ?target, "候选窗口坐标不是有限值，放弃本帧");
            return;
        }
        self.panel.setFrame_display(target, true);
        self.order_front_on_active_space();
        if !self.panel.isVisible() {
            let app = NSApplication::sharedApplication(self.mtm);
            tracing::warn!(?anchor, ?origin, ?size, number = self.panel.windowNumber(),
                on_active_space = self.panel.isOnActiveSpace(), hidden = app.isHidden(),
                policy = ?app.activationPolicy(), "候选窗口 orderFront 之后仍不可见");
        } else {
            tracing::debug!(
                ?anchor,
                ?origin,
                on_active_space = self.panel.isOnActiveSpace(),
                "候选窗口已显示"
            );
        }
    }

    /// 结束当前组句或会话时收起，同时丢掉本段锚点。
    pub fn hide(&mut self) {
        self.anchor_cache.clear();
        self.panel.orderOut(None);
    }

    /// 只为提示等界面元素暂时收起，活跃组句的锚点继续保留。
    pub fn hide_temporarily(&self) {
        self.panel.orderOut(None);
    }

    /// 切换输入会话或应用时丢弃旧锚点；下一次显示重新向应用取。
    pub fn forget_anchor(&mut self) {
        self.anchor_cache.clear();
    }

    /// 恢复显示并排到最前，确认可见且处于当前 Space；失败则换一块新面板。
    ///
    /// collection behavior 是「所有 Space + 全屏辅助」，可 macOS 26 上 WindowServer 只把面板绑到它创建时已有的 Space：
    /// 之后新开的全屏 Space（Zed 全屏就是一个）里没有它，候选框留在桌面那个 Space。用 CGS 查过，面板的 Space 列表只有桌面，
    /// 而同样设置新建的面板会绑到全部 Space；重设 collection behavior、收起再排前都不会让它重算，只有新建有用。
    /// 每次显示后同时检查可见性与 Space 归属；不可见时即使 Space 正确，也需重建面板。
    fn order_front_on_active_space(&mut self) {
        // 安装器或“隐藏其他应用”可能隐藏整个输入法；只恢复窗口不能解除应用隐藏。
        let app = NSApplication::sharedApplication(self.mtm);
        if app.isHidden() {
            app.unhideWithoutActivation();
            tracing::info!(hidden = app.isHidden(), "候选显示前已恢复被隐藏的输入法");
        }
        // orderFront 负责将已 orderOut 的窗口重新加入显示列表，再抬到其他应用前方。
        self.panel.orderFront(None);
        self.panel.orderFrontRegardless();
        if self.panel.isVisible() && self.panel.isOnActiveSpace() {
            return;
        }
        let frame = self.panel.frame();
        self.panel.orderOut(None);
        let panel = build_panel(self.mtm, &self.view, self.panel_level);
        panel.setAppearance(self.appearance.as_deref());
        panel.setFrame_display(frame, true);
        panel.orderFront(None);
        panel.orderFrontRegardless();
        self.panel = panel;
        tracing::warn!(
            recovered = self.panel.isVisible() && self.panel.isOnActiveSpace(),
            visible = self.panel.isVisible(),
            "候选窗口不可见或不在当前 Space，已换新面板"
        );
    }

    /// 外观：跟随系统时不指定，否则强制浅色 / 深色。
    pub fn set_theme(&mut self, mode: ThemeMode) {
        // SAFETY: 只读 AppKit 导出的常量名
        let name = unsafe {
            match mode {
                ThemeMode::System => None,
                ThemeMode::Light => Some(NSAppearanceNameAqua),
                ThemeMode::Dark => Some(NSAppearanceNameDarkAqua),
            }
        };
        let appearance = name.and_then(NSAppearance::appearanceNamed);
        self.panel.setAppearance(appearance.as_deref());
        self.appearance = appearance;
    }

    /// 竖排 / 横排。下一帧生效。
    pub fn set_layout(&self, layout: LayoutMode) {
        self.view.set_layout(layout);
    }

    /// 青简渲染器 / 系统绘制。下一帧生效。
    pub fn set_renderer(&self, renderer: CandidateRenderer) {
        self.view.set_renderer(renderer);
    }

    /// 候选窗字体（字族名，空为系统字体），只对青简渲染器生效。
    pub fn set_font(&self, font: &str) {
        self.view.set_font(font);
    }

    pub fn max_rows(&self) -> usize {
        self.view.theme().max_rows
    }

    /// 窗口左下角坐标：贴在光标行下方；下方放不下放上方；不出光标所在的那块屏幕。
    /// 光标矩形是零或落在所有屏幕之外（应用不支持、或给的是胡话）时以鼠标位置为准，至少落在用户看着的屏幕上。
    fn place(&self, size: NSSize, anchor: NSRect) -> NSPoint {
        let (anchor, screen) = self
            .caret_and_screen(anchor)
            .or_else(|| self.caret_and_screen(mouse_anchor(NSEvent::mouseLocation())))
            .unwrap_or_else(|| {
                (
                    mouse_anchor(NSPoint::ZERO),
                    main_screen_or_anywhere(self.mtm),
                )
            });
        let min_x = screen.origin.x;
        let max_x = (screen.origin.x + screen.size.width - size.width).max(min_x);
        let x = anchor.origin.x.clamp(min_x, max_x);
        let below = anchor.origin.y - CARET_GAP - size.height;
        let above = anchor.origin.y + anchor.size.height + CARET_GAP;
        let top = screen.origin.y + screen.size.height;
        let y = if below >= screen.origin.y {
            below
        } else if above + size.height <= top {
            above
        } else {
            // 上下都放不下（屏幕很矮或窗口很高）：贴屏幕底边，宁可盖住光标也别出屏
            screen.origin.y
        };
        // 无论怎么算，最后都要落在这块屏幕里：出屏等于不显示
        let max_y = (top - size.height).max(screen.origin.y);
        NSPoint::new(x, y.clamp(screen.origin.y, max_y))
    }

    fn known_anchor(&self, anchor: NSRect) -> Option<NSRect> {
        self.caret_and_screen(anchor).map(|(anchor, _)| anchor)
    }

    fn caret_and_screen(&self, anchor: NSRect) -> Option<(NSRect, NSRect)> {
        finite_anchor_geometry(anchor)
            .then(|| screen_containing(self.mtm, anchor.origin))
            .flatten()
            .map(|screen| (anchor, screen))
    }
}

/// 建一块面板并把内容视图装进去：无边框、不抢焦点、透明背景带阴影、不吃鼠标。
fn build_panel(
    mtm: MainThreadMarker,
    view: &CandidateView,
    level: NSWindowLevel,
) -> Retained<NSPanel> {
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
        mtm.alloc::<NSPanel>(),
        NSRect::new(NSPoint::ZERO, NSSize::new(200.0, 100.0)),
        NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        NSBackingStoreType::Buffered,
        false,
    );
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    panel.setBecomesKeyOnlyIfNeeded(true);
    panel.setIgnoresMouseEvents(true);
    // NSPanel 缺省在应用失活时自动隐藏；输入法进程从来不是前台应用，不能靠这个
    panel.setHidesOnDeactivate(false);
    panel.setCollectionBehavior(collection_behavior());
    // 不要 setFloatingPanel(true)：它会把层级改回 NSFloatingWindowLevel（3），全屏应用的 Space 里就看不见了；
    // 层级最后设，别被前面任何一项覆盖
    panel.setLevel(level);
    panel.setContentView(Some(view));
    panel
}

/// 面板的 Space 归属：出现在所有 Space 上、能与全屏应用同处一个 Space、Mission Control 里不动。
fn collection_behavior() -> NSWindowCollectionBehavior {
    NSWindowCollectionBehavior::CanJoinAllSpaces
        | NSWindowCollectionBehavior::FullScreenAuxiliary
        | NSWindowCollectionBehavior::Stationary
}

/// 包含 `point` 的那块屏幕的可见区域；哪块都不包含返回 `None`。
fn screen_containing(mtm: MainThreadMarker, point: NSPoint) -> Option<NSRect> {
    let screens = NSScreen::screens(mtm);
    let hit = screens.iter().find(|screen| {
        let frame = screen.frame();
        point.x >= frame.origin.x
            && point.x < frame.origin.x + frame.size.width
            && point.y >= frame.origin.y
            && point.y < frame.origin.y + frame.size.height
    });
    hit.map(|screen| screen.visibleFrame())
}

/// 主屏的可见区域；连主屏都没有时不限制。
fn main_screen_or_anywhere(mtm: MainThreadMarker) -> NSRect {
    NSScreen::mainScreen(mtm)
        .map(|s| s.visibleFrame())
        .unwrap_or_else(|| {
            NSRect::new(
                NSPoint::new(f64::MIN / 2.0, f64::MIN / 2.0),
                NSSize::new(f64::MAX, f64::MAX),
            )
        })
}
