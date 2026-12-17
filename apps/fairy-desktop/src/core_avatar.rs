use std::{f32::consts::TAU, time::Duration};

use gpui::{
    Animation, AnimationExt, Bounds, Canvas, PathBuilder, Pixels, Window, canvas, fill, point,
    prelude::*, px, rgb, size,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum CoreState {
    #[default]
    Idle,
    Listening,
    Thinking,
    Speaking,
    Executing,
    Error,
}

impl CoreState {
    pub(super) const ALL: [Self; 6] = [
        Self::Idle,
        Self::Listening,
        Self::Thinking,
        Self::Speaking,
        Self::Executing,
        Self::Error,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Listening => "Listening",
            Self::Thinking => "Thinking",
            Self::Speaking => "Speaking",
            Self::Executing => "Executing",
            Self::Error => "Error",
        }
    }

    fn duration(self) -> Duration {
        Duration::from_millis(match self {
            Self::Listening | Self::Speaking => 1400,
            Self::Thinking => 2000,
            Self::Executing => 3600,
            Self::Error => 2200,
            _ => 12000,
        })
    }
}

fn ease(phase: f32) -> f32 {
    let phase = phase.clamp(0., 1.);
    phase * phase * (3. - 2. * phase)
}

fn executing_angle(phase: f32) -> f32 {
    -TAU / 4.
        * [0., 0.25, 0.50, 0.75]
            .into_iter()
            .map(|start| ease((phase - start) / 0.20))
            .sum::<f32>()
}

fn alert_pulse(phase: f32) -> f32 {
    if phase < 0.18 {
        ease(phase / 0.09) * ease((0.18 - phase) / 0.09)
    } else {
        ease((phase - 0.18) / 0.08) * ease((0.36 - phase) / 0.10)
    }
}

pub(super) fn custom_core(
    path: std::path::PathBuf,
    pixels: f32,
    state: CoreState,
    motion: bool,
) -> impl IntoElement {
    let render = move |phase: f32| {
        let pulse = match state {
            CoreState::Executing => {
                ease((2. * phase % 1.) * 2.) * ease((1. - (2. * phase % 1.)) * 2.)
            }
            CoreState::Error => alert_pulse(phase),
            _ => 0.,
        };
        let scale = 1.
            - pulse
                * if state == CoreState::Error {
                    0.045
                } else {
                    0.06
                };
        gpui::div()
            .size(px(pixels))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                gpui::div()
                    .size(px(pixels * scale))
                    .rounded_full()
                    .overflow_hidden()
                    .opacity(if state == CoreState::Error {
                        1. - 0.26 * pulse
                    } else {
                        1.
                    })
                    .when(state == CoreState::Error, |image| {
                        image.border_2().border_color(rgb(0xec6979))
                    })
                    .child(gpui::img(path.clone()).size_full()),
            )
    };
    let static_icon = render(0.);
    if motion && matches!(state, CoreState::Executing | CoreState::Error) {
        let duration = if state == CoreState::Executing {
            Duration::from_millis(1800)
        } else {
            state.duration()
        };
        static_icon
            .with_animation(
                ("fairy-custom-core", state as usize),
                Animation::new(duration).repeat(),
                move |_, phase| render(phase),
            )
            .into_any_element()
    } else {
        static_icon.into_any_element()
    }
}
pub(super) fn core(pixels: f32, state: CoreState, motion: bool) -> impl IntoElement {
    let icon = artwork(pixels, state, 0.);
    if motion {
        icon.with_animation(
            ("fairy-core", state as usize),
            Animation::new(state.duration()).repeat(),
            move |_, phase| artwork(pixels, state, phase),
        )
        .into_any_element()
    } else {
        icon.into_any_element()
    }
}

fn artwork(pixels: f32, state: CoreState, phase: f32) -> Canvas<()> {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let alert = if state == CoreState::Error {
                alert_pulse(phase)
            } else {
                0.
            };
            let factor = pixels / 160. * (1. - 0.045 * alert);
            let alert_opacity = 1. - 0.26 * alert;
            let center = bounds.center();
            let at = |x: f32, y: f32| center + point(px(x * factor), px(y * factor));
            let ring = match state {
                CoreState::Executing => 0x316cff,
                CoreState::Error => 0xc44058,
                _ => 0x313bff,
            };
            circle(window, center, 76. * factor, 0xe6e8f3, alert_opacity);
            circle(window, center, 74. * factor, ring, alert_opacity);

            let pulse = matches!(state, CoreState::Listening | CoreState::Speaking);
            let scale = if pulse {
                1. - 0.04 * (TAU * phase / 2.).sin().powi(2)
            } else {
                1.
            };
            let angle = match state {
                CoreState::Executing => executing_angle(phase),
                CoreState::Error | CoreState::Listening | CoreState::Speaking => 0.,
                _ => TAU * phase,
            };
            let (sin, cos) = angle.sin_cos();
            let orbit_point = |x: f32, y: f32| {
                let (x, y) = ((x - 80.) * scale, (y - 80.) * scale);
                at(x * cos - y * sin, x * sin + y * cos)
            };
            let mut orbit = PathBuilder::fill();
            orbit.move_to(orbit_point(26., 39.));
            let radius = px(56. * factor * scale);
            for (corner, start, end) in [
                ((26., 39.), (47., 35.), (112., 29.)),
                ((132., 24.), (136., 49.), (135., 111.)),
                ((139., 132.), (113., 137.), (48., 135.)),
                ((25., 140.), (21., 112.), (24., 49.)),
            ] {
                orbit.line_to(orbit_point(corner.0, corner.1));
                orbit.line_to(orbit_point(start.0, start.1));
                orbit.arc_to(
                    point(radius, radius),
                    px(0.),
                    false,
                    true,
                    orbit_point(end.0, end.1),
                );
            }
            orbit.close();
            let opacity = if pulse {
                1. - (1. - scale) * 8.75
            } else {
                alert_opacity
            };
            let accent = if state == CoreState::Error {
                0xec6979
            } else {
                0x316cff
            };
            {
                if let Ok(path) = orbit.build() {
                    let mut ink: gpui::Hsla = rgb(0x18264a).into();
                    ink.a = opacity;
                    window.paint_path(path, ink);
                }
                for (x, y, radius, color) in [
                    (80., 80., 48., 0xe6e8f3),
                    (80., 80., 32., 0x929dd9),
                    (80., 80., 23., accent),
                    (80., 80., 17., 0x18264a),
                    (99., 101., 12., 0xe6e8f3),
                ] {
                    circle(
                        window,
                        orbit_point(x, y),
                        radius * factor * scale,
                        color,
                        opacity,
                    );
                }
            }
        },
    )
    .size(px(pixels))
}

fn circle(window: &mut Window, center: gpui::Point<Pixels>, radius: f32, color: u32, opacity: f32) {
    let radius = px(radius);
    let bounds = Bounds::new(
        center - point(radius, radius),
        size(radius * 2., radius * 2.),
    );
    let mut ink: gpui::Hsla = rgb(color).into();
    ink.a = opacity;
    window.paint_quad(fill(bounds, ink).corner_radii(radius));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executing_holds_each_quarter_turn_and_closes_the_loop() {
        for (phase, turns) in [
            (0., 0.),
            (0.225, -0.25),
            (0.475, -0.5),
            (0.725, -0.75),
            (0.975, -1.),
            (1., -1.),
        ] {
            assert!((executing_angle(phase) - turns * TAU).abs() < 0.0001);
        }
    }

    #[test]
    fn error_pulses_twice_then_rests() {
        for (phase, amplitude) in [
            (0., 0.),
            (0.09, 1.),
            (0.18, 0.),
            (0.26, 1.),
            (0.36, 0.),
            (1., 0.),
        ] {
            assert!((alert_pulse(phase) - amplitude).abs() < 0.0001);
        }
    }
}
