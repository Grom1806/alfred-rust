//! Не Windows: рук нет, каждый вызов отвечает [`DesktopError::Unavailable`].

use alfred_desktop::DesktopError;

impl alfred_desktop::UiExplore for crate::desktop::WindowsDesktop {
    fn can_explore(&self, _window: alfred_domain::WindowRef) -> bool {
        false
    }

    fn explore(
        &self,
        _window: alfred_domain::WindowRef,
        _limits: alfred_desktop::ExploreLimits,
        _known: &[(u32, u64)],
        _abort: &(dyn Fn() -> bool + Sync),
    ) -> Result<alfred_desktop::Explored, DesktopError> {
        Err(DesktopError::Unavailable)
    }
}

impl alfred_desktop::UiSnapshot for crate::desktop::WindowsDesktop {
    fn snapshot(
        &self,
        _window: alfred_domain::WindowRef,
        _limits: alfred_desktop::SnapshotLimits,
        _deadline: std::time::Duration,
    ) -> Result<Vec<alfred_desktop::RawNode>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
}

impl alfred_desktop::UiHands for crate::desktop::WindowsDesktop {
    fn tap(
        &self,
        _window: alfred_domain::WindowRef,
        _point: (i32, i32),
    ) -> Result<(), DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn partial(&self, _window: alfred_domain::WindowRef) -> bool {
        false
    }
    fn focused_value(&self) -> Result<Option<Box<str>>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn focused_is_password(&self) -> Result<bool, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn dialog_in_focus(&self) -> Result<Option<Vec<alfred_desktop::Focused>>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn focused_element(&self) -> Result<Option<alfred_desktop::Focused>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn focused_is_cell(&self) -> Result<bool, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn focused_runtime_id(&self) -> Result<Option<Box<[i32]>>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn can_send_keys(&self, _chord: &str) -> bool {
        false
    }
    fn send_keys(
        &self,
        _window: alfred_domain::WindowRef,
        _chord: &str,
    ) -> Result<(), DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn can_send_sequence(&self, _sequence: &str) -> bool {
        false
    }
    fn send_sequence(
        &self,
        _window: alfred_domain::WindowRef,
        _sequence: &str,
    ) -> Result<(), DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn act(
        &self,
        _window: alfred_domain::WindowRef,
        _el: &alfred_desktop::UiElement,
        _op: &alfred_desktop::UiOp,
        _deadline: std::time::Duration,
    ) -> Result<alfred_desktop::UiActed, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn read(
        &self,
        _window: alfred_domain::WindowRef,
        _el: &alfred_desktop::UiElement,
        _deadline: std::time::Duration,
    ) -> Result<alfred_desktop::ElementState, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn find_by_id(
        &self,
        _window: alfred_domain::WindowRef,
        _id: &str,
    ) -> Result<Option<alfred_desktop::UiElement>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn content(
        &self,
        _window: alfred_domain::WindowRef,
        _limits: alfred_desktop::ContentLimits,
        _deadline: std::time::Duration,
    ) -> Result<alfred_desktop::Content, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn inside(
        &self,
        _window: alfred_domain::WindowRef,
        _el: &alfred_desktop::UiElement,
        _deadline: std::time::Duration,
    ) -> Result<Vec<alfred_desktop::UiElement>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn outside_documents(
        &self,
        _window: alfred_domain::WindowRef,
    ) -> Result<Vec<alfred_desktop::UiElement>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn in_view(
        &self,
        _window: alfred_domain::WindowRef,
        _el: &alfred_desktop::UiElement,
        _deadline: std::time::Duration,
    ) -> Result<Vec<alfred_desktop::UiElement>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn open_text(
        &self,
        _window: alfred_domain::WindowRef,
        _document: Option<&alfred_desktop::UiElement>,
        _max_chars: usize,
        _deadline: std::time::Duration,
    ) -> Result<Option<alfred_desktop::OpenText>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn states(
        &self,
        _window: alfred_domain::WindowRef,
        _all: &[alfred_desktop::UiElement],
        _budget: std::time::Duration,
    ) -> Vec<Option<alfred_desktop::ElementState>> {
        Vec::new()
    }
    fn field_text(
        &self,
        _window: alfred_domain::WindowRef,
        _deadline: std::time::Duration,
    ) -> Result<alfred_desktop::FieldText, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn select_piece(
        &self,
        _window: alfred_domain::WindowRef,
        _field: &alfred_desktop::FieldText,
        _cut: std::ops::Range<usize>,
        _deadline: std::time::Duration,
    ) -> Result<(), DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn selected_text(
        &self,
        _window: alfred_domain::WindowRef,
        _document: &alfred_desktop::UiElement,
        _max_chars: usize,
        _deadline: std::time::Duration,
    ) -> Result<Option<alfred_desktop::OpenText>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn properties(
        &self,
        _window: alfred_domain::WindowRef,
        _limits: alfred_desktop::PropertyLimits,
        _deadline: std::time::Duration,
    ) -> Result<alfred_desktop::Properties, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn click_field(
        &self,
        _window: alfred_domain::WindowRef,
        _el: &alfred_desktop::UiElement,
        _stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn input_at(&self) -> Result<alfred_desktop::InputAt, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn input_back(&self, _window: alfred_domain::WindowRef) -> Result<bool, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn input_focused_within(&self, _area: alfred_desktop::UiRect) -> bool {
        false
    }
    fn drag(
        &self,
        _window: alfred_domain::WindowRef,
        _path: &[(i32, i32)],
        _stop: &dyn Fn() -> bool,
    ) -> Result<(), DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn turn_events(&self, _on: bool) {}
    fn find(
        &self,
        _window: alfred_domain::WindowRef,
        _query: &alfred_desktop::UiQuery,
    ) -> Result<Vec<alfred_desktop::UiElement>, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn invoke(
        &self,
        _window: alfred_domain::WindowRef,
        _el: &alfred_desktop::UiElement,
        _deadline: std::time::Duration,
    ) -> Result<alfred_desktop::InvokeOutcome, DesktopError> {
        Err(DesktopError::Unavailable)
    }
    fn set_text(
        &self,
        _window: alfred_domain::WindowRef,
        _el: &alfred_desktop::UiElement,
        _text: &str,
        _deadline: std::time::Duration,
    ) -> Result<alfred_desktop::InvokeOutcome, DesktopError> {
        Err(DesktopError::Unavailable)
    }
}
