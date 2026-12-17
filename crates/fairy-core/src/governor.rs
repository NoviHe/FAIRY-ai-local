use std::time::Duration;

const GIB: u64 = 1024 * 1024 * 1024;
const MIB: u64 = 1024 * 1024;

const RAM_WARNING: u64 = 3 * GIB;
const RAM_CRITICAL: u64 = 2 * GIB;
const RAM_RECOVERY: u64 = 3 * GIB + GIB / 2;
const VRAM_WARNING: u64 = 768 * MIB;
const VRAM_CRITICAL: u64 = 384 * MIB;
const VRAM_RECOVERY: u64 = GIB;
const DISK_WARNING: u64 = 15 * GIB;
const DISK_CRITICAL: u64 = 10 * GIB;
const DISK_RECOVERY: u64 = 20 * GIB;
const INTERACTIVE_RAM_RESERVE: u64 = 512 * MIB;

const RAM_WARNING_DWELL: Duration = Duration::from_secs(15);
const RAM_CRITICAL_DWELL: Duration = Duration::from_secs(10);
const VRAM_WARNING_DWELL: Duration = Duration::from_secs(10);
const VRAM_CRITICAL_DWELL: Duration = Duration::from_secs(5);
const RECOVERY_DWELL: Duration = Duration::from_secs(30);
const RECOVERY_COOLDOWN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ResourceSample {
    pub ram_available_bytes: Option<u64>,
    pub dedicated_vram_free_bytes: Option<u64>,
    pub disk_available_bytes: Option<u64>,
    pub oom: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ResourceState {
    #[default]
    Normal,
    Pressure,
    Critical,
    Recovery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkClass {
    Essential,
    Interactive,
    Heavy,
    Optional,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    Allow,
    Defer,
    Reject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GovernorDecision {
    pub state: ResourceState,
    pub admission: Admission,
    pub max_pending: u8,
    pub max_heavy_workers: u8,
    pub reason: &'static str,
}

#[derive(Debug, Clone, Copy, Default)]
struct LowSince {
    ram_warning: Option<Duration>,
    ram_critical: Option<Duration>,
    vram_warning: Option<Duration>,
    vram_critical: Option<Duration>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Causes {
    ram: bool,
    vram: bool,
    disk: bool,
    oom: bool,
}

impl Causes {
    fn any(self) -> bool {
        self.ram || self.vram || self.disk || self.oom
    }

    fn recovered_by(self, sample: ResourceSample) -> bool {
        (!self.ram
            || sample
                .ram_available_bytes
                .is_some_and(|value| value >= RAM_RECOVERY))
            && (!self.vram
                || sample
                    .dedicated_vram_free_bytes
                    .is_some_and(|value| value >= VRAM_RECOVERY))
            && (!self.disk
                || sample
                    .disk_available_bytes
                    .is_some_and(|value| value >= DISK_RECOVERY))
            && (!self.oom || !sample.oom)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ResourceGovernor {
    state: ResourceState,
    latest: ResourceSample,
    latest_time: Duration,
    sampled: bool,
    lows: LowSince,
    causes: Causes,
    recovery_since: Option<Duration>,
    recovery_entered: Option<Duration>,
}

impl ResourceGovernor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> ResourceState {
        self.state
    }

    /// Apply one monotonic resource sample and update the governor state.
    ///
    /// The caller owns the clock. Non-monotonic samples are ignored.
    pub fn sample(&mut self, now: Duration, sample: ResourceSample) -> ResourceState {
        if self.sampled && now < self.latest_time {
            return self.state;
        }
        self.sampled = true;
        self.latest_time = now;
        self.latest = sample;
        self.update_low_timers(now, sample);
        if sample.oom || self.ram_critical_elapsed(now) || self.vram_critical_elapsed(now) {
            self.causes.oom |= sample.oom;
            self.causes.ram |= self.ram_critical_elapsed(now);
            self.causes.vram |= self.vram_critical_elapsed(now);
            self.enter(ResourceState::Critical);
            return self.state;
        }

        if sample
            .disk_available_bytes
            .is_some_and(|value| value < DISK_CRITICAL)
        {
            self.causes.disk = true;
            self.enter(ResourceState::Critical);
            return self.state;
        }

        let warning = self.ram_warning_elapsed(now)
            || self.vram_warning_elapsed(now)
            || sample
                .disk_available_bytes
                .is_some_and(|value| value < DISK_WARNING);

        if warning {
            if self.ram_warning_elapsed(now) {
                self.causes.ram = true;
            }
            if self.vram_warning_elapsed(now) {
                self.causes.vram = true;
            }
            if sample
                .disk_available_bytes
                .is_some_and(|value| value < DISK_WARNING)
            {
                self.causes.disk = true;
            }
            if self.state != ResourceState::Critical {
                self.enter(ResourceState::Pressure);
            }
            self.recovery_since = None;
            return self.state;
        }

        if self.state == ResourceState::Pressure || self.state == ResourceState::Critical {
            if self.causes.any() && self.causes.recovered_by(sample) {
                let since = *self.recovery_since.get_or_insert(now);
                if now.saturating_sub(since) >= RECOVERY_DWELL {
                    self.enter(ResourceState::Recovery);
                    self.recovery_entered = Some(now);
                }
            } else {
                self.recovery_since = None;
            }
            return self.state;
        }

        if self.state == ResourceState::Recovery {
            let elapsed = self
                .recovery_entered
                .map(|entered| now.saturating_sub(entered))
                .unwrap_or_default();
            if elapsed >= RECOVERY_COOLDOWN {
                self.state = ResourceState::Normal;
                self.causes = Causes::default();
                self.recovery_since = None;
                self.recovery_entered = None;
            }
        }
        self.state
    }

    pub fn decision(&self, class: WorkClass) -> GovernorDecision {
        let (mut admission, mut max_pending, mut max_heavy_workers, mut reason) = match (
            self.state, class,
        ) {
            (_, WorkClass::Essential) => {
                (Admission::Allow, 2, 1, "Pekerjaan esensial tetap tersedia.")
            }
            (ResourceState::Critical, WorkClass::Interactive) => (
                Admission::Defer,
                0,
                0,
                "Tekanan sumber daya kritis menunda pekerjaan interaktif.",
            ),
            (ResourceState::Critical, WorkClass::Heavy) => (
                Admission::Reject,
                0,
                0,
                "Tekanan sumber daya kritis memblokir pekerjaan berat.",
            ),
            (ResourceState::Critical, WorkClass::Optional) => (
                Admission::Defer,
                0,
                0,
                "Tekanan sumber daya kritis menunda pekerjaan opsional.",
            ),
            (ResourceState::Recovery, WorkClass::Interactive) => (
                Admission::Allow,
                1,
                0,
                "Masa pemulihan mengizinkan pekerjaan interaktif singkat.",
            ),
            (ResourceState::Recovery, WorkClass::Heavy) => (
                Admission::Defer,
                0,
                0,
                "Masa pemulihan menunda pekerjaan berat.",
            ),
            (ResourceState::Recovery, WorkClass::Optional) => (
                Admission::Defer,
                0,
                0,
                "Masa pemulihan menunda pekerjaan opsional.",
            ),
            (ResourceState::Pressure, WorkClass::Interactive) => (
                Admission::Allow,
                1,
                0,
                "Pekerjaan interaktif singkat tetap tersedia saat tekanan.",
            ),
            (ResourceState::Pressure, WorkClass::Heavy) => (
                Admission::Defer,
                0,
                0,
                "Tekanan berkepanjangan menunda pekerjaan berat.",
            ),
            (ResourceState::Pressure, WorkClass::Optional) => (
                Admission::Defer,
                0,
                0,
                "Tekanan menunda pekerjaan opsional.",
            ),
            (ResourceState::Normal, WorkClass::Interactive) => (
                Admission::Allow,
                2,
                1,
                "Pekerjaan interaktif berada dalam batas antrean normal.",
            ),
            (ResourceState::Normal, WorkClass::Heavy) => {
                if self
                    .latest
                    .ram_available_bytes
                    .is_some_and(|value| value >= RAM_WARNING)
                {
                    (
                        Admission::Allow,
                        2,
                        1,
                        "Cadangan RAM terukur memenuhi syarat pekerjaan berat.",
                    )
                } else {
                    (
                        Admission::Defer,
                        0,
                        0,
                        "Pekerjaan berat memerlukan minimal 3 GiB RAM tersedia yang terukur.",
                    )
                }
            }
            (ResourceState::Normal, WorkClass::Optional) => {
                if !self.sampled || self.has_unknown_sensor() {
                    (
                        Admission::Defer,
                        0,
                        0,
                        "Pekerjaan opsional menunggu sensor sumber daya yang terukur.",
                    )
                } else if self
                    .latest
                    .ram_available_bytes
                    .is_some_and(|value| value >= GIB)
                {
                    (
                        Admission::Allow,
                        2,
                        1,
                        "Kapasitas sumber daya terukur mengizinkan pekerjaan opsional.",
                    )
                } else {
                    (
                        Admission::Defer,
                        0,
                        0,
                        "Pekerjaan opsional memerlukan minimal 1 GiB RAM tersedia yang terukur.",
                    )
                }
            }
        };

        if matches!(
            self.state,
            ResourceState::Critical | ResourceState::Recovery
        ) {
            max_heavy_workers = 0;
        }
        if class == WorkClass::Interactive
            && self
                .latest
                .ram_available_bytes
                .is_some_and(|value| value < INTERACTIVE_RAM_RESERVE)
        {
            admission = Admission::Defer;
            max_pending = 0;
            reason = "Pekerjaan interaktif ditunda karena RAM tersedia di bawah 512 MiB.";
        }
        if class == WorkClass::Heavy
            && self
                .latest
                .dedicated_vram_free_bytes
                .is_some_and(|value| value < VRAM_CRITICAL)
        {
            admission = Admission::Reject;
            max_pending = 0;
            max_heavy_workers = 0;
            reason = "Pekerjaan berat diblokir karena VRAM tersedia di bawah 384 MiB.";
        }

        GovernorDecision {
            state: self.state,
            admission,
            max_pending,
            max_heavy_workers,
            reason,
        }
    }

    fn has_unknown_sensor(&self) -> bool {
        self.latest.ram_available_bytes.is_none()
            || self.latest.dedicated_vram_free_bytes.is_none()
            || self.latest.disk_available_bytes.is_none()
    }

    fn enter(&mut self, state: ResourceState) {
        if self.state != state {
            self.state = state;
            self.recovery_since = None;
            self.recovery_entered = None;
        }
    }

    fn update_low_timers(&mut self, now: Duration, sample: ResourceSample) {
        update_timer(
            &mut self.lows.ram_warning,
            now,
            sample
                .ram_available_bytes
                .is_some_and(|value| value < RAM_WARNING),
        );
        update_timer(
            &mut self.lows.ram_critical,
            now,
            sample
                .ram_available_bytes
                .is_some_and(|value| value < RAM_CRITICAL),
        );
        update_timer(
            &mut self.lows.vram_warning,
            now,
            sample
                .dedicated_vram_free_bytes
                .is_some_and(|value| value < VRAM_WARNING),
        );
        update_timer(
            &mut self.lows.vram_critical,
            now,
            sample
                .dedicated_vram_free_bytes
                .is_some_and(|value| value < VRAM_CRITICAL),
        );
    }

    fn ram_warning_elapsed(&self, now: Duration) -> bool {
        elapsed(self.lows.ram_warning, now, RAM_WARNING_DWELL)
    }

    fn ram_critical_elapsed(&self, now: Duration) -> bool {
        elapsed(self.lows.ram_critical, now, RAM_CRITICAL_DWELL)
    }

    fn vram_warning_elapsed(&self, now: Duration) -> bool {
        elapsed(self.lows.vram_warning, now, VRAM_WARNING_DWELL)
    }

    fn vram_critical_elapsed(&self, now: Duration) -> bool {
        elapsed(self.lows.vram_critical, now, VRAM_CRITICAL_DWELL)
    }
}

fn update_timer(timer: &mut Option<Duration>, now: Duration, below: bool) {
    if below {
        timer.get_or_insert(now);
    } else {
        *timer = None;
    }
}

fn elapsed(start: Option<Duration>, now: Duration, threshold: Duration) -> bool {
    start.is_some_and(|start| now.saturating_sub(start) >= threshold)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn healthy() -> ResourceSample {
        ResourceSample {
            ram_available_bytes: Some(8 * GIB),
            dedicated_vram_free_bytes: Some(2 * GIB),
            disk_available_bytes: Some(100 * GIB),
            oom: false,
        }
    }

    #[test]
    fn ram_pressure_requires_continuous_fifteen_seconds_and_resets_when_unknown() {
        let mut governor = ResourceGovernor::new();
        let mut sample = healthy();
        sample.ram_available_bytes = Some(2500 * MIB);
        assert_eq!(
            governor.sample(Duration::ZERO, sample),
            ResourceState::Normal
        );
        sample.ram_available_bytes = None;
        assert_eq!(
            governor.sample(Duration::from_secs(20), sample),
            ResourceState::Normal
        );
        sample.ram_available_bytes = Some(2500 * MIB);
        assert_eq!(
            governor.sample(Duration::from_secs(21), sample),
            ResourceState::Normal
        );
        assert_eq!(
            governor.sample(Duration::from_secs(36), sample),
            ResourceState::Pressure
        );
    }

    #[test]
    fn ram_critical_requires_ten_seconds_but_oom_is_immediate() {
        let mut governor = ResourceGovernor::new();
        let mut sample = healthy();
        sample.ram_available_bytes = Some(GIB);
        assert_eq!(
            governor.sample(Duration::ZERO, sample),
            ResourceState::Normal
        );
        assert_eq!(
            governor.sample(Duration::from_secs(10), sample),
            ResourceState::Critical
        );

        let mut next = ResourceGovernor::new();
        sample.oom = true;
        assert_eq!(next.sample(Duration::ZERO, sample), ResourceState::Critical);
    }

    #[test]
    fn vram_dwell_and_disk_thresholds_match_policy() {
        let mut governor = ResourceGovernor::new();
        let mut sample = healthy();
        sample.dedicated_vram_free_bytes = Some(300 * MIB);
        assert_eq!(
            governor.sample(Duration::ZERO, sample),
            ResourceState::Normal
        );
        assert_eq!(
            governor.sample(Duration::from_secs(5), sample),
            ResourceState::Critical
        );

        let mut disk = ResourceGovernor::new();
        sample = healthy();
        sample.disk_available_bytes = Some(14 * GIB);
        assert_eq!(disk.sample(Duration::ZERO, sample), ResourceState::Pressure);
        sample.disk_available_bytes = Some(9 * GIB);
        assert_eq!(
            disk.sample(Duration::from_secs(1), sample),
            ResourceState::Critical
        );
    }

    #[test]
    fn recovery_requires_resource_hysteresis_thirty_seconds_and_cooldown() {
        let mut governor = ResourceGovernor::new();
        let mut low = healthy();
        low.ram_available_bytes = Some(GIB);
        governor.sample(Duration::ZERO, low);
        governor.sample(Duration::from_secs(10), low);
        assert_eq!(governor.state(), ResourceState::Critical);

        let mut recovered = healthy();
        recovered.ram_available_bytes = Some(4 * GIB);
        governor.sample(Duration::from_secs(11), recovered);
        assert_eq!(
            governor.sample(Duration::from_secs(41), recovered),
            ResourceState::Recovery
        );
        assert_eq!(
            governor.decision(WorkClass::Heavy).admission,
            Admission::Defer
        );
        assert_eq!(
            governor.sample(Duration::from_secs(101), recovered),
            ResourceState::Normal
        );
    }

    #[test]
    fn admission_keeps_short_interactive_and_defers_unknown_optional_work() {
        let mut governor = ResourceGovernor::new();
        let mut sample = healthy();
        sample.ram_available_bytes = None;
        governor.sample(Duration::ZERO, sample);
        assert_eq!(
            governor.decision(WorkClass::Optional).admission,
            Admission::Defer
        );
        assert_eq!(
            governor.decision(WorkClass::Essential).admission,
            Admission::Allow
        );

        sample.ram_available_bytes = Some(2500 * MIB);
        governor.sample(Duration::from_secs(1), sample);
        governor.sample(Duration::from_secs(16), sample);
        assert_eq!(governor.state(), ResourceState::Pressure);
        assert_eq!(
            governor.decision(WorkClass::Interactive).admission,
            Admission::Allow
        );
        assert_eq!(
            governor.decision(WorkClass::Heavy).admission,
            Admission::Defer
        );
    }

    #[test]
    fn admission_blocks_heavy_on_immediate_low_vram_and_reserves_interactive_ram() {
        let mut governor = ResourceGovernor::new();
        let mut sample = healthy();
        sample.dedicated_vram_free_bytes = Some(VRAM_CRITICAL - 1);
        governor.sample(Duration::ZERO, sample);
        let heavy = governor.decision(WorkClass::Heavy);
        assert_eq!(heavy.state, ResourceState::Normal);
        assert_eq!(heavy.admission, Admission::Reject);
        assert_eq!(heavy.max_heavy_workers, 0);

        sample = healthy();
        sample.ram_available_bytes = Some(INTERACTIVE_RAM_RESERVE - 1);
        let mut low_ram = ResourceGovernor::new();
        low_ram.sample(Duration::ZERO, sample);
        let interactive = low_ram.decision(WorkClass::Interactive);
        assert_eq!(interactive.admission, Admission::Defer);
        assert_eq!(interactive.max_pending, 0);
    }

    #[test]
    fn non_monotonic_samples_are_ignored() {
        let mut governor = ResourceGovernor::new();
        let mut sample = healthy();
        sample.ram_available_bytes = Some(GIB);
        governor.sample(Duration::from_secs(10), sample);
        assert_eq!(
            governor.sample(Duration::from_secs(9), healthy()),
            ResourceState::Normal
        );
        assert_eq!(
            governor.sample(Duration::from_secs(20), sample),
            ResourceState::Critical
        );
    }
}
