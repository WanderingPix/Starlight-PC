use gpui::*;
use log::warn;
use std::collections::HashSet;

use crate::theme::{self, ThemeExt};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::skeleton::Skeleton;
use gpui_component::{Icon, IconName};

// ---------------------------------------------------------------------------
// Among Us AppID / Depot constants
// ---------------------------------------------------------------------------
pub const AMONG_US_APP_ID: u32 = 945360;
pub const AMONG_US_DEPOT_ID: u32 = 945361;

// ---------------------------------------------------------------------------
// Data types
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct GameVersion {
    /// Branch name, e.g. "public", "beta", "2023.11.28"
    pub branch: String,
    /// Manifest GID from Steam depot
    pub manifest_gid: u64,
    /// Unix timestamp of when this manifest was last updated
    pub time_updated: u64,
    /// Human-readable size estimate (optional, fetched from manifest metadata)
    pub size_mb: Option<u64>,
}

impl GameVersion {
    pub fn formatted_date(&self) -> String {
        // Simple conversion from unix timestamp
        let secs = self.time_updated;
        if secs == 0 {
            return "Unknown date".to_string();
        }
        // Manual UTC date formatting (no chrono dependency assumed)
        let days_since_epoch = secs / 86400;
        let years_since_1970 = days_since_epoch / 365; // rough
        let year = 1970 + years_since_1970;
        format!("~{year}") // replace with chrono if available
    }

    pub fn display_name(&self) -> String {
        match self.branch.as_str() {
            "public" => "Stable (Public)".to_string(),
            "beta" => "Beta".to_string(),
            "experimental" => "Experimental".to_string(),
            other => other.to_string(),
        }
    }

    pub fn install_dir_name(&self) -> String {
        format!("among_us_{}", self.branch)
    }
}

// ---------------------------------------------------------------------------
// Per-version install state
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum VersionInstallState {
    Idle,
    Downloading { progress: f32, current_chunk: usize, total_chunks: usize },
    Done,
    Failed(String),
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum VersionsEvent {
    Launched(String), // branch name
}

impl EventEmitter<VersionsEvent> for VersionsView {}

// ---------------------------------------------------------------------------
// Page load state
// ---------------------------------------------------------------------------

enum LoadState {
    Loading,
    Loaded(Vec<GameVersion>),
    Failed(String),
}

// ---------------------------------------------------------------------------
// Main view
// ---------------------------------------------------------------------------

pub struct VersionsView {
    load_state: LoadState,
    /// branch names that are fully installed on disk
    installed: HashSet<String>,
    /// per-branch ongoing install state
    install_states: std::collections::HashMap<String, VersionInstallState>,
    /// base directory where game versions are installed
    install_root: std::path::PathBuf,
    error: Option<String>,
}

impl VersionsView {
    pub fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let install_root = dirs::data_local_dir()
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .join("among_us_versions");

        let view = Self {
            load_state: LoadState::Loading,
            installed: HashSet::new(),
            install_states: Default::default(),
            install_root: install_root.clone(),
            error: None,
        };

        // Kick off async fetch
        cx.spawn(async move |this, cx| {
            // Fetch available versions + scan installed dirs concurrently
            let (versions_result, installed_set) = cx
                .background_executor()
                .spawn(async move {
                    let versions = fetch_game_versions().await;
                    let installed = scan_installed(&install_root);
                    (versions, installed)
                })
                .await;

            let _ = this.update(cx, |this, cx| {
                this.installed = installed_set;
                this.load_state = match versions_result {
                    Ok(mut versions) => {
                        // Latest → oldest
                        versions.sort_by(|a, b| b.time_updated.cmp(&a.time_updated));
                        LoadState::Loaded(versions)
                    }
                    Err(e) => {
                        warn!("Failed to fetch game versions: {e}");
                        LoadState::Failed(e.to_string())
                    }
                };
                cx.notify();
            });
        })
            .detach();

        view
    }

    // -----------------------------------------------------------------------
    // Actions
    // -----------------------------------------------------------------------

    fn start_install(&mut self, version: GameVersion, cx: &mut Context<Self>) {
        let branch = version.branch.clone();
        self.install_states.insert(
            branch.clone(),
            VersionInstallState::Downloading { progress: 0.0, current_chunk: 0, total_chunks: 0 },
        );
        cx.notify();

        let install_path = self.install_root.join(version.install_dir_name());

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { install_version(&version, &install_path).await })
                .await;

            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.install_states
                            .insert(branch.clone(), VersionInstallState::Done);
                        this.installed.insert(branch);
                    }
                    Err(e) => {
                        this.install_states
                            .insert(branch, VersionInstallState::Failed(e.to_string()));
                    }
                }
                cx.notify();
            });
        })
            .detach();
    }

    fn dismiss_error(&mut self, branch: &str, cx: &mut Context<Self>) {
        self.install_states.remove(branch);
        cx.notify();
    }

    // -----------------------------------------------------------------------
    // Rendering helpers
    // -----------------------------------------------------------------------

    fn render_header(&self) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .pb_6()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(FontWeight::BOLD)
                            .child("Game Versions"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(0x6b7280))
                            .child("Among Us · Steam Depot 945361"),
                    ),
            )
    }

    fn render_version_card(
        &self,
        version: &GameVersion,
        is_installed: bool,
        theme: &crate::theme::Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let install_state = self.install_states.get(&version.branch).cloned();
        let branch = version.branch.clone();
        let version_clone = version.clone();

        let status_badge = if is_installed {
            Some(
                div()
                    .px_2()
                    .py(px(2.0))
                    .rounded_md()
                    .bg(rgba(0x16a34a30))
                    .text_xs()
                    .text_color(rgb(0x4ade80))
                    .child("Installed"),
            )
        } else {
            None
        };

        let action_area: AnyElement = match &install_state {
            Some(VersionInstallState::Downloading { progress, current_chunk, total_chunks }) => {
                let pct = (*progress * 100.0) as u32;
                let chunk_info = if *total_chunks > 0 {
                    format!("  {current_chunk}/{total_chunks} chunks")
                } else {
                    String::new()
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w_full()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0x60a5fa))
                                    .child(format!("Downloading… {pct}%{chunk_info}")),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(4.0))
                            .rounded_full()
                            .bg(rgb(0x374151))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(rgb(0x3b82f6))
                                    .w(relative(*progress)),
                            ),
                    )
                    .into_any_element()
            }

            Some(VersionInstallState::Done) => div()
                .flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(0x4ade80))
                        .child("✓ Install complete"),
                )
                .into_any_element(),

            Some(VersionInstallState::Failed(msg)) => {
                let err = msg.clone();
                let dismiss_branch = branch.clone();
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(0xf87171))
                            .child(format!("Failed: {err}")),
                    )
                    .child(
                        Button::new(SharedString::from(format!("dismiss-{}", branch)))
                            .label("Dismiss")
                            .on_click(cx.listener(move |this, _, _window, cx| {
                                this.dismiss_error(&dismiss_branch, cx);
                            })),
                    )
                    .into_any_element()
            }

            None if is_installed => div()
                .flex()
                .gap_2()
                .child(
                    Button::new(SharedString::from(format!("reinstall-{}", branch)))
                        .label("Reinstall")
                        .icon(Icon::new(IconName::RotateCcw))
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.start_install(version_clone.clone(), cx);
                        })),
                )
                .into_any_element(),

            None => {
                let v = version.clone();
                Button::new(SharedString::from(format!("install-{}", branch)))
                    .primary()
                    .icon(Icon::new(IconName::Download))
                    .label("Install")
                    .on_click(cx.listener(move |this, _, _window, cx| {
                        this.start_install(v.clone(), cx);
                    }))
                    .into_any_element()
            }
        };

        div()
            .id(SharedString::from(format!("version-{}", version.branch)))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded_lg()
            .bg(theme.sidebar_background)
            .border_1()
            .border_color(theme.border)
            // Top row: name + badge
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(version.display_name()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_3()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.text_muted)
                                            .child(format!("Manifest: {}", version.manifest_gid)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.text_muted)
                                            .child(version.formatted_date()),
                                    )
                                    .children(version.size_mb.map(|mb| {
                                        div()
                                            .text_xs()
                                            .text_color(theme.text_muted)
                                            .child(format!("~{mb} MB"))
                                    })),
                            ),
                    )
                    .children(status_badge),
            )
            // Bottom row: action
            .child(div().flex().items_center().child(action_area))
    }

    fn render_section_heading(label: &str, count: usize, theme: &crate::theme::Theme) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .gap_2()
            .pb_3()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_muted)
                    .child(label.to_uppercase()),
            )
            .child(
                div()
                    .px_2()
                    .py(px(1.0))
                    .rounded_full()
                    .bg(theme.border)
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(count.to_string()),
            )
    }
}

// ---------------------------------------------------------------------------
// Render
// ---------------------------------------------------------------------------

impl Render for VersionsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();

        let body: AnyElement = match &self.load_state {
            LoadState::Loading => {
                let skeletons: Vec<AnyElement> = (0..4)
                    .map(|_| {
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_4()
                            .rounded_lg()
                            .bg(theme.sidebar_background)
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .child(Skeleton::new().w_1_3().h_5().rounded_md())
                                    .child(Skeleton::new().w(px(60.0)).h_5().rounded_md()),
                            )
                            .child(Skeleton::new().w_2_3().h_3().rounded_md())
                            .child(Skeleton::new().w(px(80.0)).h_7().rounded_md())
                            .into_any_element()
                    })
                    .collect();
                div().flex().flex_col().gap_3().children(skeletons).into_any_element()
            }

            LoadState::Failed(msg) => div()
                .text_color(rgb(0xef4444))
                .child(format!("Failed to fetch versions: {msg}"))
                .into_any_element(),

            LoadState::Loaded(versions) => {
                let installed_refs: Vec<&GameVersion> = versions
                    .iter()
                    .filter(|v| self.installed.contains(&v.branch))
                    .collect();

                let available_refs: Vec<&GameVersion> = versions
                    .iter()
                    .filter(|v| !self.installed.contains(&v.branch))
                    .collect();

                let mut sections: Vec<AnyElement> = Vec::new();

                // --- Installed section ---
                if !installed_refs.is_empty() {
                    let heading = Self::render_section_heading(
                        "Installed",
                        installed_refs.len(),
                        &theme,
                    );
                    let cards: Vec<AnyElement> = installed_refs
                        .iter()
                        .map(|v| {
                            self.render_version_card(v, true, &theme, cx).into_any_element()
                        })
                        .collect();

                    sections.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .mb_6()
                            .child(heading)
                            .children(cards)
                            .into_any_element(),
                    );
                }

                // --- Available section ---
                if !available_refs.is_empty() {
                    let heading = Self::render_section_heading(
                        "Available",
                        available_refs.len(),
                        &theme,
                    );
                    let cards: Vec<AnyElement> = available_refs
                        .iter()
                        .map(|v| {
                            self.render_version_card(v, false, &theme, cx).into_any_element()
                        })
                        .collect();

                    sections.push(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(heading)
                            .children(cards)
                            .into_any_element(),
                    );
                }

                if sections.is_empty() {
                    div()
                        .text_color(theme.text_muted)
                        .child("No versions found.")
                        .into_any_element()
                } else {
                    div().flex().flex_col().children(sections).into_any_element()
                }
            }
        };

        div()
            .id("versions-page")
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_y_scroll()
            .font_family(theme::FONT_FAMILY)
            .text_color(theme.text)
            .text_size(px(14.0))
            .p_8()
            .pt(px(48.0))
            .child(self.render_header())
            .children(self.error.clone().map(|msg| {
                div()
                    .mb_4()
                    .rounded_md()
                    .bg(rgb(0x7f1d1d))
                    .p_3()
                    .text_color(theme.text)
                    .child(msg)
            }))
            .child(body)
    }
}

// ---------------------------------------------------------------------------
// Backend — delegates to steam_service
// ---------------------------------------------------------------------------

/// Fetch all available branches/versions for Among Us from Steam CM (anonymous).
async fn fetch_game_versions() -> anyhow::Result<Vec<GameVersion>> {
    crate::backend::steam_service::fetch_game_versions().await
}

/// Scan the install root for already-installed branch directories.
fn scan_installed(root: &std::path::Path) -> HashSet<String> {
    let mut set = HashSet::new();
    let Ok(entries) = std::fs::read_dir(root) else { return set };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        // Directories are named "among_us_<branch>"
        if let Some(branch) = name.strip_prefix("among_us_") {
            if entry.path().join(".installed").exists() {
                set.insert(branch.to_string());
            }
        }
    }
    set
}

/// Download and install a game version, reporting progress via a callback.
async fn install_version(
    version: &GameVersion,
    dest: &std::path::Path,
    on_progress: crate::backend::steam_service::ProgressFn,
) -> anyhow::Result<()> {
    crate::backend::steam_service::install_version(version, dest, on_progress).await
}