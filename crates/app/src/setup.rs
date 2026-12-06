//! The first start's setup in one window (#1839): the video helpers (yt-dlp, ffmpeg and a
//! JavaScript runtime) and the browser extension, as the steps of one window with Back, Next and
//! the steps on top, instead of a window each, one after the other. A step this start doesn't
//! need is left out (the helpers are there), every step can be passed with Next without doing
//! anything, and nothing is downloaded until one of the helpers' Install buttons is pressed.
//! Closing the window or Finish ends the setup for good: the app marks the helpers asked
//! (settings.rs), as the separate windows did. The extension's own window still offers it at
//! later starts, until a browser has it (extension.rs).

use egui::vec2;

use crate::dialogs::{DIALOG_FOOT, DIALOG_PAD, Outcome, foot_of};
use crate::ink::{self, Look};
use crate::winui;

/// The window's width.
const W: f32 = 480.0;
/// The page's planned height, until the window has measured it ([`crate::dialogs::content_h`]).
const PAGE: f32 = 380.0;

/// A step of the setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Helpers,
    Extension,
}

impl Step {
    /// The step's name over its page (translated where shown).
    fn name(self) -> &'static str {
        match self {
            // i18n: a step of the first start's setup window: yt-dlp, ffmpeg and Node.js, the programs that download videos
            Step::Helpers => crate::i18n::mark("Video helpers"),
            // i18n: a step of the first start's setup window: the extension that hands the browser's downloads to MDM
            Step::Extension => crate::i18n::mark("Browser extension"),
        }
    }

    /// The step `/show setup:<name>` opens at (screenshots, tests).
    pub fn named(name: &str) -> Option<Step> {
        match name {
            "helpers" => Some(Step::Helpers),
            "extension" => Some(Step::Extension),
            _ => None,
        }
    }
}

/// What this start still needs, as the app finds it: the helpers never offered and one missing,
/// the extension worth offering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Need {
    pub helpers: bool,
    pub extension: bool,
}

impl Need {
    /// Every step (`/show setup`).
    pub const ALL: Need = Need {
        helpers: true,
        extension: true,
    };
}

/// Whether the setup is due at this start: the helpers were never asked (a first start, or one
/// that ended before the setup did). A setup finished or closed once never comes back; the
/// extension alone is offered by its own window (extension.rs).
pub fn due(helpers_asked: bool) -> bool {
    !helpers_asked
}

/// The steps the setup goes through and the one shown: the window's logic, apart from drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flow {
    steps: Vec<Step>,
    at: usize,
}

impl Flow {
    /// The steps `need` asks for, in their order, at the first; None when there is none (no
    /// window then).
    pub fn new(need: Need) -> Option<Flow> {
        let steps: Vec<Step> = [
            (need.helpers, Step::Helpers),
            (need.extension, Step::Extension),
        ]
        .into_iter()
        .filter_map(|(wanted, step)| wanted.then_some(step))
        .collect();
        (!steps.is_empty()).then_some(Flow { steps, at: 0 })
    }

    /// The step shown.
    pub fn step(&self) -> Step {
        self.steps[self.at]
    }

    /// The steps, in order.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// The step shown's place, from 0.
    pub fn at(&self) -> usize {
        self.at
    }

    /// Whether Back has a step to go back to.
    pub fn can_back(&self) -> bool {
        self.at > 0
    }

    /// Whether the step shown is the last: its Next is Finish.
    pub fn is_last(&self) -> bool {
        self.at + 1 == self.steps.len()
    }

    /// Back to the step before (none before the first).
    pub fn back(&mut self) {
        self.at = self.at.saturating_sub(1);
    }

    /// On to the next step; true when the step shown was the last (Finish: the setup is done).
    pub fn next(&mut self) -> bool {
        if self.is_last() {
            return true;
        }
        self.at += 1;
        false
    }

    /// Shown at `step`, when it is one of its steps.
    pub fn go_to(&mut self, step: Step) {
        if let Some(at) = self.steps.iter().position(|s| *s == step) {
            self.at = at;
        }
    }
}

/// The setup's window.
pub struct Setup {
    flow: Flow,
    helpers: Option<crate::helpers::Offer>,
    extension: Option<crate::extension::Extension>,
}

impl Setup {
    /// The setup for `need`; None when it needs no step.
    pub fn new(need: Need) -> Option<Setup> {
        let flow = Flow::new(need)?;
        Some(Setup {
            helpers: need.helpers.then(crate::helpers::Offer::new),
            extension: need.extension.then(crate::extension::Extension::new),
            flow,
        })
    }

    /// Shown at `step` (`/show setup:helpers`).
    pub fn at(mut self, step: Step) -> Setup {
        self.flow.go_to(step);
        self
    }

    /// Open while shown; Done on Finish, Closed when closed before (Close, Escape, the window's
    /// ×). Either way the setup is over.
    pub fn show(&mut self, ctx: &egui::Context, rt: &tokio::runtime::Handle) -> Outcome<()> {
        let step = self.flow.step();
        // As tall as the step's words took last frame.
        let h = 14.0 + crate::dialogs::content_h(ctx, "setup", PAGE) + 12.0 + DIALOG_FOOT;
        let out = crate::dialogs::window_of_main(
            ctx,
            "setup",
            // i18n: title of the first start's setup window (the video helpers, the browser extension)
            "Welcome to Custom Download Manager",
            [W, h],
            false,
            ink::bg(),
            |ui, o| self.body(ui, o, h, rt),
        );
        // A new step: the window's text boxes and focus start afresh on it.
        if self.flow.step() != step {
            ctx.request_repaint();
        }
        out
    }

    fn body(
        &mut self,
        ui: &mut egui::Ui,
        o: egui::Pos2,
        h: f32,
        rt: &tokio::runtime::Handle,
    ) -> Outcome<()> {
        use crate::i18n::t;
        ink::style(ui);
        let step = self.flow.step();
        let (headline, subline) = match step {
            Step::Helpers => match &self.helpers {
                Some(h) => (h.headline(), h.subline()),
                None => ("", ""),
            },
            Step::Extension => (crate::extension::headline(), crate::extension::subline()),
        };
        let names: Vec<&str> = self
            .flow
            .steps()
            .iter()
            .map(|s| crate::i18n::t(s.name()))
            .collect();
        let step_of = crate::i18n::fmt(
            // i18n: what a screen reader says of the first start's setup window's steps; {n} = this step's number, {total} = how many, {name} = its name (Video helpers, Browser extension)
            t("Step {n} of {total}: {name}"),
            &[
                ("n", &crate::i18n::integer(self.flow.at() as u64 + 1)),
                ("total", &crate::i18n::integer(names.len() as u64)),
                ("name", names[self.flow.at()]),
            ],
        );
        let room = egui::Rect::from_min_size(
            o + vec2(DIALOG_PAD, 14.0),
            vec2(W - 2.0 * DIALOG_PAD, 2000.0),
        );
        let at = self.flow.at();
        let page = ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
            // The steps: a bar each, filled up to the one shown, and where it stands in words.
            ui.horizontal(|ui| {
                for i in 0..names.len() {
                    let (rc, _) = ui.allocate_exact_size(vec2(22.0, 3.0), egui::Sense::hover());
                    let fill = if i <= at { ink::amber() } else { ink::raise() };
                    ui.painter().rect_filled(rc, 1.5, fill);
                }
                ui.add_space(4.0);
                ink::caps(ui, &step_of);
            });
            ui.add_space(8.0);
            ink::heading(ui, headline, subline);
            ui.add_space(10.0);
            match step {
                Step::Helpers => {
                    if let Some(offer) = &mut self.helpers {
                        offer.page(ui, rt);
                    }
                }
                Step::Extension => {
                    if let Some(ext) = &mut self.extension {
                        ext.page(ui);
                    }
                }
            }
        });
        crate::dialogs::grow_px(ui.ctx(), "setup", page.response.rect.height());

        // Back, Next (Finish on the last step) and Close, as a wizard's.
        let foot = foot_of(o, W, h);
        let last = self.flow.is_last();
        let can_back = self.flow.can_back();
        let close = !last
            && ui
                .scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(foot)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    |ui| ink::button_sized(ui, t("Close"), Look::Plain, 72.0, 28.0).clicked(),
                )
                .inner;
        let (back, forward_b) = ink::footer(ui, foot, |ui| {
            let forward_b = ink::button_sized(
                ui,
                if last {
                    // i18n: button of the first start's setup window, on its last step: the setup is done
                    t("Finish")
                } else {
                    // i18n: button of the first start's setup window: the next step
                    t("Next")
                },
                Look::Solid,
                72.0,
                28.0,
            );
            ui.add_space(2.0);
            let back = ui
                .add_enabled_ui(can_back, |ui| {
                    // i18n: button of the first start's setup window: the step before
                    ink::button_sized(ui, t("Back"), Look::Plain, 72.0, 28.0).clicked()
                })
                .inner;
            (back, forward_b)
        });
        // The window opens with the focus on Next where no box has it: a screen reader says it,
        // not just the title (#1407).
        if ui.memory(|m| m.focused().is_none()) {
            forward_b.request_focus();
        }
        let next = forward_b.clicked() || winui::enter_pressed(ui);
        if back && can_back {
            self.flow.back();
            ui.memory_mut(|m| m.surrender_focus(forward_b.id));
            return Outcome::Open;
        }
        if close || winui::escape_pressed(ui) {
            return Outcome::Closed;
        }
        if next {
            if self.flow.next() {
                return Outcome::Done(());
            }
            ui.memory_mut(|m| m.surrender_focus(forward_b.id));
        }
        Outcome::Open
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A first start with nothing chosen yet: the two steps in order; Next goes through them,
    /// Finish on the last ends the setup, and nothing in the flow downloads or applies anything.
    #[test]
    fn next_goes_through_every_step_then_finishes() {
        let mut flow = Flow::new(Need::ALL).unwrap();
        assert_eq!(flow.steps(), [Step::Helpers, Step::Extension]);
        assert_eq!(flow.step(), Step::Helpers);
        assert!(!flow.can_back() && !flow.is_last());
        assert!(!flow.next());
        assert_eq!(flow.step(), Step::Extension);
        assert!(flow.is_last());
        assert!(flow.next(), "Finish on the last step ends the setup");
    }

    /// Back returns to the step before, never before the first; Next after it goes on again.
    #[test]
    fn back_returns_to_the_step_before() {
        let mut flow = Flow::new(Need::ALL).unwrap();
        flow.back();
        assert_eq!(flow.step(), Step::Helpers, "no step before the first");
        flow.next();
        assert_eq!(flow.step(), Step::Extension);
        assert!(flow.can_back());
        flow.back();
        assert_eq!(flow.step(), Step::Helpers);
        assert!(!flow.can_back());
        assert!(!flow.next());
        assert_eq!(flow.step(), Step::Extension);
    }

    /// Every step can be passed: Next alone, from the first to Finish, takes as many presses as
    /// there are steps, whatever was needed.
    #[test]
    fn every_step_can_be_skipped() {
        for helpers in [false, true] {
            for extension in [false, true] {
                let need = Need { helpers, extension };
                let Some(mut flow) = Flow::new(need) else {
                    continue;
                };
                let n = flow.steps().len();
                let presses = (1..).find(|_| flow.next()).unwrap();
                assert_eq!(presses, n, "{need:?}");
            }
        }
    }

    /// Only what this start needs is a step: the helpers are there already, or the extension
    /// isn't worth offering; the order stays.
    #[test]
    fn only_the_steps_needed_are_shown() {
        let flow = Flow::new(Need {
            helpers: false,
            ..Need::ALL
        })
        .unwrap();
        assert_eq!(flow.steps(), [Step::Extension]);
        // One step: no Back, and its Next is Finish.
        assert!(!flow.can_back() && flow.is_last());
        // Nothing needed: no window at all.
        assert_eq!(Flow::new(Need::default()), None);
    }

    /// A setup finished or closed once (the helpers asked) never comes back.
    #[test]
    fn a_finished_setup_never_comes_back() {
        assert!(!due(true));
        assert!(due(false));
    }

    /// `/show setup:<step>` opens at that step when it is one of the setup's; another name or a
    /// step left out keeps the first.
    #[test]
    fn a_setup_opens_at_a_named_step() {
        let mut flow = Flow::new(Need::ALL).unwrap();
        flow.go_to(Step::named("extension").unwrap());
        assert_eq!(flow.step(), Step::Extension);
        assert_eq!(Step::named("nothing"), None);
        let mut flow = Flow::new(Need {
            helpers: false,
            ..Need::ALL
        })
        .unwrap();
        flow.go_to(Step::Helpers);
        assert_eq!(flow.step(), Step::Extension);
    }
}
