use crate::collector::Snapshot;
use crate::fd::LimitValue;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsightSeverity {
    Critical,
    Warning,
    Info,
    Good,
}

impl InsightSeverity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Critical => "CRITICAL",
            Self::Warning => "WARNING",
            Self::Info => "INFO",
            Self::Good => "HEALTHY",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Insight {
    pub severity: InsightSeverity,
    pub title: String,
    pub detail: String,
    pub metric: Option<String>,
}

impl Insight {
    fn new(
        severity: InsightSeverity,
        title: impl Into<String>,
        detail: impl Into<String>,
        metric: Option<String>,
    ) -> Self {
        Self { severity, title: title.into(), detail: detail.into(), metric }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HealthSummary {
    pub severity: InsightSeverity,
    pub label: &'static str,
}

pub fn health(insights: &[Insight]) -> HealthSummary {
    if insights.iter().any(|insight| insight.severity == InsightSeverity::Critical) {
        HealthSummary { severity: InsightSeverity::Critical, label: "Critical signals" }
    } else if insights.iter().any(|insight| insight.severity == InsightSeverity::Warning) {
        HealthSummary { severity: InsightSeverity::Warning, label: "Needs attention" }
    } else if insights.iter().any(|insight| insight.severity == InsightSeverity::Good) {
        HealthSummary { severity: InsightSeverity::Good, label: "Healthy" }
    } else {
        HealthSummary { severity: InsightSeverity::Info, label: "Observing" }
    }
}

pub fn analyze(
    snapshot: &Snapshot,
    history: &[&Snapshot],
    pinned: Option<&Snapshot>,
) -> Vec<Insight> {
    let mut insights = Vec::new();
    analyze_cpu(snapshot, &mut insights);
    analyze_pressure(snapshot, &mut insights);
    analyze_memory(snapshot, history, &mut insights);
    analyze_threads(snapshot, &mut insights);
    analyze_io(snapshot, &mut insights);
    analyze_network(snapshot, &mut insights);
    analyze_files(snapshot, &mut insights);
    analyze_security(snapshot, &mut insights);
    if let Some(baseline) = pinned {
        analyze_baseline(snapshot, baseline, &mut insights);
    }
    let visibility = visibility_gaps(snapshot);
    if !visibility.is_empty() {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "Visibility notes",
            visibility.join("; "),
            None,
        ));
    } else if !insights.iter().any(|insight| {
        matches!(insight.severity, InsightSeverity::Critical | InsightSeverity::Warning)
    }) {
        insights.push(Insight::new(
            InsightSeverity::Good,
            "No immediate pressure signals",
            "Available CPU, memory, I/O, network, and descriptor checks are within thresholds.",
            None,
        ));
    }
    insights
}

fn analyze_cpu(snapshot: &Snapshot, insights: &mut Vec<Insight>) {
    if snapshot.basic.cpu_valid {
        let cpu = snapshot.basic.cpu_permyriad;
        if cpu > 10_000 {
            insights.push(Insight::new(
                InsightSeverity::Info,
                "Multi-core process CPU",
                format!(
                    "{} is using {:.2}% of a single CPU's capacity; this can span multiple cores.",
                    display_name(snapshot),
                    cpu as f64 / 100.0
                ),
                Some(format!("{:.2}%", cpu as f64 / 100.0)),
            ));
        } else if cpu >= 9_000 {
            insights.push(Insight::new(
                InsightSeverity::Warning,
                "Process is CPU-bound",
                format!(
                    "{} is consuming {:.2}% of one CPU; check hot threads for runnable work.",
                    display_name(snapshot),
                    cpu as f64 / 100.0
                ),
                Some(format!("{:.2}%", cpu as f64 / 100.0)),
            ));
        }
    }

    if let Some(usage) = snapshot.system.cpu.usage {
        if usage.busy >= 9_500 {
            insights.push(Insight::new(
                InsightSeverity::Critical,
                "System CPU saturation",
                "Total CPU busy time is above 95%; runnable work may be delayed.",
                Some(format!("{:.2}% busy", usage.busy as f64 / 100.0)),
            ));
        } else if usage.busy >= 8_500 {
            insights.push(Insight::new(
                InsightSeverity::Warning,
                "System CPU is busy",
                "Total CPU busy time is above 85%; inspect per-core hotspots and load.",
                Some(format!("{:.2}% busy", usage.busy as f64 / 100.0)),
            ));
        }
        if usage.iowait >= 2_000 {
            insights.push(Insight::new(
                InsightSeverity::Warning,
                "Elevated CPU I/O wait",
                "CPUs are spending significant time waiting for block I/O.",
                Some(format!("{:.2}% iowait", usage.iowait as f64 / 100.0)),
            ));
        }
        if usage.steal >= 1_000 {
            insights.push(Insight::new(
                InsightSeverity::Warning,
                "CPU steal time detected",
                "The hypervisor is taking CPU time from this virtual machine.",
                Some(format!("{:.2}% steal", usage.steal as f64 / 100.0)),
            ));
        }
    }

    if let (Some(load), false) = (snapshot.system.load.one, snapshot.system.cpu.cores.is_empty()) {
        let cores = snapshot.system.cpu.cores.len().max(1) as f64;
        if load > cores * 2.0 {
            insights.push(Insight::new(
                InsightSeverity::Warning,
                "Run queue exceeds core count",
                format!(
                    "One-minute load is {load:.2} across {} logical CPUs; load includes uninterruptible tasks.",
                    snapshot.system.cpu.cores.len()
                ),
                Some(format!("{load:.2} load")),
            ));
        }
    }
}

fn analyze_pressure(snapshot: &Snapshot, insights: &mut Vec<Insight>) {
    for (label, resource) in [
        ("CPU", &snapshot.system.pressure.cpu),
        ("memory", &snapshot.system.pressure.memory),
        ("I/O", &snapshot.system.pressure.io),
    ] {
        analyze_pressure_resource("Host-wide", label, resource, false, insights);
    }
    if snapshot.cgroup.available {
        for (label, resource) in [
            ("CPU", &snapshot.cgroup.pressure.cpu),
            ("memory", &snapshot.cgroup.pressure.memory),
            ("I/O", &snapshot.cgroup.pressure.io),
        ] {
            analyze_pressure_resource("Cgroup", label, resource, true, insights);
        }
    }
}

fn analyze_pressure_resource(
    scope: &str,
    label: &str,
    resource: &crate::system::PsiResource,
    cgroup: bool,
    insights: &mut Vec<Insight>,
) {
    let Some(some) = resource.some else {
        return;
    };
    let avg10 = some.avg10 as f64 / 100.0;
    let full = resource.full.map(|line| line.avg10 as f64 / 100.0);
    let title = if cgroup {
        match avg10 {
            value if value >= 20.0 => format!("Severe cgroup {label} pressure"),
            value if value >= 5.0 => format!("Elevated cgroup {label} pressure"),
            _ => return,
        }
    } else {
        match avg10 {
            value if value >= 20.0 => format!("Severe {label} pressure"),
            value if value >= 5.0 => format!("Elevated {label} pressure"),
            _ => return,
        }
    };
    let severity = if avg10 >= 20.0 { InsightSeverity::Critical } else { InsightSeverity::Warning };
    insights.push(Insight::new(
        severity,
        title,
        format!(
            "{scope} PSI reports tasks stalled on {label}; avg10 some={avg10:.2}%{}.",
            full.map(|value| format!(", full={value:.2}%")).unwrap_or_default()
        ),
        Some(format!("{avg10:.2}% stalled")),
    ));
}

fn analyze_memory(snapshot: &Snapshot, history: &[&Snapshot], insights: &mut Vec<Insight>) {
    let memory = &snapshot.system.memory;
    if let (Some(total), Some(available)) = (memory.total_kb, memory.available_kb) {
        if total > 0 {
            let available_pct = available as f64 * 100.0 / total as f64;
            if available_pct < 5.0 {
                insights.push(Insight::new(
                    InsightSeverity::Critical,
                    "System memory is nearly exhausted",
                    "MemAvailable is below 5% of MemTotal; reclaim or OOM kills are likely.",
                    Some(format!("{available_pct:.2}% available")),
                ));
            } else if available_pct < 12.0 {
                insights.push(Insight::new(
                    InsightSeverity::Warning,
                    "System memory is low",
                    "MemAvailable is below 12% of MemTotal; inspect process RSS and swap activity.",
                    Some(format!("{available_pct:.2}% available")),
                ));
            }
        }
    }

    if let (Some(total), Some(free)) = (memory.swap_total_kb, memory.swap_free_kb) {
        if total > 0 && free.saturating_mul(100) / total < 10 {
            insights.push(Insight::new(
                InsightSeverity::Warning,
                "Swap space is nearly full",
                "Less than 10% of configured swap remains free.",
                Some(format!(
                    "{} used",
                    crate::util::format_compact_size(
                        total.saturating_sub(free).saturating_mul(1024),
                        None
                    )
                )),
            ));
        }
    }

    if let Some(swap_kb) = snapshot.memory_pressure.swap_kb {
        if swap_kb > 0 {
            insights.push(Insight::new(
                InsightSeverity::Info,
                "Process has swapped memory",
                "Some process pages are in swap; latency may rise if they are faulted back.",
                Some(crate::util::format_compact_size(swap_kb.saturating_mul(1024), None)),
            ));
        }
    }

    let samples = history
        .iter()
        .filter_map(|snapshot| snapshot.memory_pressure.rss_kb.filter(|rss_kb| *rss_kb > 0))
        .collect::<Vec<_>>();
    if let (Some(first), Some(current)) = (samples.first().copied(), samples.last().copied()) {
        let growth = current.saturating_sub(first);
        if samples.len() >= 5
            && growth > 16 * 1024
            && first > 0
            && current.saturating_mul(100) >= first.saturating_mul(120)
        {
            insights.push(Insight::new(
                InsightSeverity::Warning,
                "RSS is trending upward",
                format!(
                    "Resident memory grew from {} to {} across retained samples; check for a leak or warm-up.",
                    crate::util::format_compact_size(first.saturating_mul(1024), None),
                    crate::util::format_compact_size(current.saturating_mul(1024), None)
                ),
                Some(format!(
                    "+{}",
                    crate::util::format_compact_size(growth.saturating_mul(1024), None)
                )),
            ));
        }
    }

    if let Some(rollup) = &snapshot.process_extra.smaps_rollup {
        if let Some(pss) = rollup.pss_kb {
            insights.push(Insight::new(
                InsightSeverity::Info,
                "Proportional memory available",
                "PSS includes a proportional share of shared mappings; do not add PSS to RSS.",
                Some(format!(
                    "PSS {}",
                    crate::util::format_compact_size(pss.saturating_mul(1024), None)
                )),
            ));
        }
    }
}

fn analyze_threads(snapshot: &Snapshot, insights: &mut Vec<Insight>) {
    let blocked = snapshot.threads.iter().filter(|thread| thread.state == 'D').count();
    if blocked > 0 {
        insights.push(Insight::new(
            InsightSeverity::Warning,
            "Threads in uninterruptible sleep",
            format!("{blocked} thread(s) are in D state, commonly waiting on kernel I/O."),
            Some(format!("{blocked} blocked")),
        ));
    }
    if snapshot.threads.iter().any(|thread| thread.state == 'Z') {
        insights.push(Insight::new(
            InsightSeverity::Warning,
            "Zombie thread entry",
            "A thread is in Z state; its parent must reap it before the PID can be reused.",
            None,
        ));
    }
    if snapshot.thread_count > 1_000 {
        insights.push(Insight::new(
            InsightSeverity::Warning,
            "Very high thread count",
            "More than 1,000 threads can increase scheduling and stack-memory overhead.",
            Some(snapshot.thread_count.to_string()),
        ));
    } else if snapshot.thread_count > 200 {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "High thread count",
            "More than 200 threads are present; review pool sizing if this is unexpected.",
            Some(snapshot.thread_count.to_string()),
        ));
    }

    let status = &snapshot.process_extra.status;
    if let (Some(voluntary), Some(nonvoluntary)) =
        (status.voluntary_ctxt_switches, status.nonvoluntary_ctxt_switches)
    {
        let total = voluntary.saturating_add(nonvoluntary);
        if total > 0 && nonvoluntary.saturating_mul(100) / total >= 30 {
            insights.push(Insight::new(
                InsightSeverity::Info,
                "Frequent involuntary scheduling",
                "At least 30% of recorded context switches were involuntary; this can reflect preemption or contention.",
                Some(format!(
                    "{} involuntary",
                    nonvoluntary
                )),
            ));
        }
    }
    if let Some(schedstat) = &snapshot.process_extra.schedstat {
        let accounted = schedstat.running_ns.saturating_add(schedstat.waiting_ns);
        if accounted > 0 && schedstat.waiting_ns.saturating_mul(100) / accounted >= 30 {
            insights.push(Insight::new(
                InsightSeverity::Warning,
                "Significant run-queue wait",
                "The main thread spent at least 30% of accounted scheduler time waiting to run.",
                Some(format!("{}% waiting", schedstat.waiting_ns.saturating_mul(100) / accounted)),
            ));
        }
    }
}

fn analyze_io(snapshot: &Snapshot, insights: &mut Vec<Insight>) {
    if !snapshot.io_stats.available {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "Process I/O is unavailable",
            crate::render::io_unavailable_reason(snapshot.io_stats.error.as_ref()),
            None,
        ));
    } else if snapshot.io_stats.rates_valid
        && snapshot.io_stats.read_bps.saturating_add(snapshot.io_stats.write_bps)
            > 256 * 1024 * 1024
    {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "High process I/O rate",
            "The process is reading and writing more than 256 MiB/s in aggregate.",
            Some(format!(
                "{}/s",
                crate::util::format_compact_size(
                    snapshot.io_stats.read_bps.saturating_add(snapshot.io_stats.write_bps),
                    None
                )
            )),
        ));
    }
}

fn analyze_network(snapshot: &Snapshot, insights: &mut Vec<Insight>) {
    let network = &snapshot.network_brief;
    if !network.inventory_complete {
        insights.push(Insight::new(
            InsightSeverity::Warning,
            "Socket inventory is incomplete",
            "Some socket tables or descriptor entries could not be read; network totals may be partial.",
            None,
        ));
    }
    let mut seen_inodes = std::collections::HashSet::new();
    let retransmits: u64 = snapshot
        .sockets
        .iter()
        .filter(|socket| seen_inodes.insert(socket.inode))
        .map(|socket| socket.retransmits_per_second)
        .fold(0u64, u64::saturating_add);
    if retransmits > 0 {
        insights.push(Insight::new(
            InsightSeverity::Warning,
            "TCP retransmits are active",
            "Retransmission rates can indicate packet loss, congestion, or an unhealthy peer.",
            Some(format!("{retransmits}/s")),
        ));
    }
    if network.rates_valid && network.rx_bps.saturating_add(network.tx_bps) > 100 * 1024 * 1024 {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "High process network throughput",
            "Owned TCP lifetime counters show more than 100 MiB/s in aggregate.",
            Some(format!(
                "{}/s",
                crate::util::format_compact_size(
                    network.rx_bps.saturating_add(network.tx_bps),
                    None
                )
            )),
        ));
    }
}

fn analyze_files(snapshot: &Snapshot, insights: &mut Vec<Insight>) {
    let inventory = &snapshot.fd_inventory;
    if !inventory.available {
        return;
    }
    if !inventory.complete {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "Descriptor inventory is partial",
            inventory.error.as_deref().unwrap_or("some descriptor entries could not be read"),
            None,
        ));
    }
    if let Some(utilization) = inventory.nofile.utilization(inventory.total) {
        if utilization >= 0.9 {
            insights.push(Insight::new(
                InsightSeverity::Critical,
                "File descriptor limit nearly reached",
                "Open descriptors exceed 90% of the soft RLIMIT_NOFILE.",
                Some(if utilization.is_finite() {
                    format!("{:.1}% used", utilization * 100.0)
                } else {
                    "soft limit 0 exceeded".to_string()
                }),
            ));
        } else if utilization >= 0.7 {
            insights.push(Insight::new(
                InsightSeverity::Warning,
                "File descriptor usage is high",
                "Open descriptors exceed 70% of the soft RLIMIT_NOFILE.",
                Some(if utilization.is_finite() {
                    format!("{:.1}% used", utilization * 100.0)
                } else {
                    "soft limit 0 exceeded".to_string()
                }),
            ));
        }
    }
    if inventory.counts.deleted_files > 0 {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "Open deleted files",
            "Deleted files remain allocated until their descriptors are closed.",
            Some(format!("{} file(s)", inventory.counts.deleted_files)),
        ));
    }
    if inventory.entries_truncated {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "Descriptor detail is truncated",
            format!(
                "Showing details for the lowest {} of {} descriptors.",
                inventory.entries.len(),
                inventory.total
            ),
            None,
        ));
    }
    if let LimitValue::Unlimited = inventory.nofile.soft {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "No finite descriptor soft limit",
            "RLIMIT_NOFILE is unlimited, so descriptor utilization cannot be calculated.",
            None,
        ));
    }
}

fn analyze_security(snapshot: &Snapshot, insights: &mut Vec<Insight>) {
    let security = &snapshot.process_extra.security;
    if let Some(tracer) = security.tracer_pid.filter(|pid| *pid > 0) {
        insights.push(Insight::new(
            InsightSeverity::Warning,
            "Process is being traced",
            "Another process is attached with ptrace; this can affect behavior and performance.",
            Some(format!("tracer PID {tracer}")),
        ));
    }
    if let Some(context) = &security.lsm_context {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "LSM security context",
            "The kernel security module reports the following context for this process.",
            Some(context.clone()),
        ));
    }
    if security.seccomp == Some(0) {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "No seccomp filter",
            "Seccomp is disabled for this process; this is inventory, not a vulnerability verdict.",
            None,
        ));
    }
    if let Some(capability) = security.cap_effective.value {
        let count = capability.count_ones();
        if count > 0 {
            insights.push(Insight::new(
                InsightSeverity::Info,
                "Effective capabilities",
                "Capability names are decoded from the process effective set; user namespaces can scope them.",
                Some(format!("{count} capability bit(s)")),
            ));
        }
    }
}

fn analyze_baseline(snapshot: &Snapshot, baseline: &Snapshot, insights: &mut Vec<Insight>) {
    if let (Some(current_rss), Some(baseline_rss)) =
        (snapshot.memory_pressure.rss_kb, baseline.memory_pressure.rss_kb)
    {
        let rss_delta = current_rss as i128 - baseline_rss as i128;
        if rss_delta.unsigned_abs() >= 16 * 1024 {
            insights.push(Insight::new(
                InsightSeverity::Info,
                "RSS changed from pinned baseline",
                format!(
                    "Baseline {} at {}, current {}.",
                    crate::util::format_compact_size(baseline_rss.saturating_mul(1024), None),
                    baseline.capture_finished_at,
                    crate::util::format_compact_size(current_rss.saturating_mul(1024), None)
                ),
                Some(format!(
                    "{}{} ",
                    if rss_delta >= 0 { "+" } else { "-" },
                    crate::util::format_compact_size(
                        u64::try_from(rss_delta.unsigned_abs())
                            .unwrap_or(u64::MAX)
                            .saturating_mul(1024),
                        None
                    )
                )),
            ));
        }
    }
    if snapshot.thread_count != baseline.thread_count {
        insights.push(Insight::new(
            InsightSeverity::Info,
            "Thread count changed from baseline",
            format!(
                "Baseline {} thread(s), current {} thread(s).",
                baseline.thread_count, snapshot.thread_count
            ),
            Some(format!("{:+}", snapshot.thread_count as i128 - baseline.thread_count as i128)),
        ));
    }
}

fn visibility_gaps(snapshot: &Snapshot) -> Vec<String> {
    let mut gaps = Vec::new();
    if !snapshot.basic.cpu_valid {
        gaps.push("process CPU rate unavailable".to_string());
    }
    if [
        snapshot.memory_pressure.rss_kb,
        snapshot.memory_pressure.anon_kb,
        snapshot.memory_pressure.file_kb,
        snapshot.memory_pressure.shmem_kb,
        snapshot.memory_pressure.vsz_kb,
        snapshot.memory_pressure.swap_kb,
    ]
    .into_iter()
    .any(|value| value.is_none())
    {
        gaps.push("process memory counters unavailable".to_string());
    }
    if !snapshot.io_stats.available {
        gaps.push("process I/O statistics unavailable".to_string());
    }
    if !snapshot.network_brief.rates_valid {
        gaps.push("process network rates unavailable".to_string());
    }
    if !snapshot.system.cpu.available {
        gaps.push("system CPU statistics unavailable (host scope)".to_string());
    } else if snapshot.system.cpu.usage.is_none() {
        gaps.push("system CPU rate unavailable (host scope)".to_string());
    }
    if !snapshot.system.memory.available {
        gaps.push("system memory unavailable (host scope)".to_string());
    } else if snapshot.system.memory.total_kb.is_none()
        || snapshot.system.memory.available_kb.is_none()
    {
        gaps.push("system memory availability counters incomplete (host scope)".to_string());
    }
    for (label, resource) in [
        ("CPU", &snapshot.system.pressure.cpu),
        ("memory", &snapshot.system.pressure.memory),
        ("I/O", &snapshot.system.pressure.io),
    ] {
        if !resource.available {
            gaps.push(format!("{label} PSI unavailable (host scope)"));
        } else if resource.some.is_none() {
            gaps.push(format!("{label} PSI has no current sample (host scope)"));
        }
    }
    if !snapshot.cgroup.available {
        gaps.push(
            snapshot
                .cgroup
                .error
                .as_deref()
                .map(|error| format!("cgroup metrics unavailable: {error}"))
                .unwrap_or_else(|| "cgroup metrics unavailable".to_string()),
        );
    } else {
        for (label, resource) in [
            ("CPU", &snapshot.cgroup.pressure.cpu),
            ("memory", &snapshot.cgroup.pressure.memory),
            ("I/O", &snapshot.cgroup.pressure.io),
        ] {
            if !resource.available {
                gaps.push(format!("cgroup {label} PSI unavailable"));
            } else if resource.some.is_none() {
                gaps.push(format!("cgroup {label} PSI has no current sample"));
            }
        }
    }
    if snapshot.process_extra.smaps_rollup.is_none() {
        gaps.push("PSS/smaps_rollup unavailable".to_string());
    }
    if !snapshot.fd_inventory.available {
        gaps.push("descriptor inventory unavailable".to_string());
    } else if !snapshot.fd_inventory.complete {
        gaps.push("descriptor inventory partial".to_string());
    }
    gaps
}

fn display_name(snapshot: &Snapshot) -> String {
    if snapshot.basic.comm.is_empty() {
        format!("PID {}", snapshot.basic.pid)
    } else {
        crate::util::terminal_safe(&snapshot.basic.comm)
    }
}

#[derive(Debug, Clone)]
pub struct TimelineEvent {
    pub timestamp: String,
    pub title: String,
    pub detail: String,
    pub severity: InsightSeverity,
}

pub fn timeline_events(history: &[&Snapshot]) -> Vec<TimelineEvent> {
    let mut events = Vec::new();
    for pair in history.windows(2) {
        let previous = pair[0];
        let current = pair[1];
        let mut push = |severity, title: String, detail: String| {
            events.push(TimelineEvent {
                timestamp: current.captured_at.clone(),
                title,
                detail,
                severity,
            });
        };
        if previous.basic.start_time_ticks != current.basic.start_time_ticks
            || previous.basic.pid != current.basic.pid
        {
            push(
                InsightSeverity::Info,
                "Process identity changed".to_string(),
                format!("{} -> {}", previous.basic.pid, current.basic.pid),
            );
        }
        if previous.thread_count != current.thread_count {
            push(
                InsightSeverity::Info,
                "Thread count changed".to_string(),
                format!("{} -> {}", previous.thread_count, current.thread_count),
            );
        }
        if previous.network_brief.sockets_total != current.network_brief.sockets_total {
            push(
                InsightSeverity::Info,
                "Socket count changed".to_string(),
                format!(
                    "{} -> {}",
                    previous.network_brief.sockets_total, current.network_brief.sockets_total
                ),
            );
        }
        if previous.io_stats.available != current.io_stats.available {
            push(
                InsightSeverity::Warning,
                "I/O availability changed".to_string(),
                format!(
                    "{} -> {}",
                    availability(previous.io_stats.available),
                    availability(current.io_stats.available)
                ),
            );
        }
        if previous.network_brief.inventory_complete != current.network_brief.inventory_complete {
            push(
                InsightSeverity::Warning,
                "Network inventory changed".to_string(),
                format!(
                    "{} -> {}",
                    completeness(previous.network_brief.inventory_complete),
                    completeness(current.network_brief.inventory_complete)
                ),
            );
        }
        if previous.basic.cpu_valid
            && current.basic.cpu_valid
            && previous.basic.cpu_permyriad < 9_000
            && current.basic.cpu_permyriad >= 9_000
        {
            push(
                InsightSeverity::Warning,
                "CPU crossed 90%".to_string(),
                format!(
                    "{:.2}% -> {:.2}%",
                    previous.basic.cpu_permyriad as f64 / 100.0,
                    current.basic.cpu_permyriad as f64 / 100.0
                ),
            );
        }
        if let (Some(current_rss), Some(previous_rss)) =
            (current.memory_pressure.rss_kb, previous.memory_pressure.rss_kb)
        {
            if current_rss > previous_rss.saturating_mul(2)
                && current_rss.saturating_sub(previous_rss) > 64 * 1024
            {
                push(
                    InsightSeverity::Warning,
                    "RSS doubled".to_string(),
                    format!(
                        "{} -> {}",
                        crate::util::format_compact_size(previous_rss.saturating_mul(1024), None),
                        crate::util::format_compact_size(current_rss.saturating_mul(1024), None)
                    ),
                );
            }
        }
    }
    if events.len() > 80 {
        events.drain(0..events.len() - 80);
    }
    events
}

fn availability(value: bool) -> &'static str {
    if value {
        "available"
    } else {
        "unavailable"
    }
}

fn completeness(value: bool) -> &'static str {
    if value {
        "complete"
    } else {
        "partial"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collector::{BasicInfo, IoStats, MemoryPressure, NetworkBrief};
    use crate::fd::{FdInventory, LimitValue, NoFileLimit};

    fn snapshot() -> Snapshot {
        Snapshot {
            basic: BasicInfo {
                pid: 123,
                comm: "demo".to_string(),
                cpu_valid: true,
                cpu_permyriad: 9_500,
                ..BasicInfo::default()
            },
            memory_pressure: MemoryPressure { rss_kb: Some(2048), ..MemoryPressure::default() },
            thread_count: 2,
            ..Snapshot::default()
        }
    }

    fn fully_observed_snapshot() -> Snapshot {
        let mut snapshot = snapshot();
        snapshot.basic.cpu_permyriad = 1_000;
        snapshot.memory_pressure = MemoryPressure {
            rss_kb: Some(2_048),
            anon_kb: Some(1_024),
            file_kb: Some(768),
            shmem_kb: Some(256),
            vsz_kb: Some(8_192),
            swap_kb: Some(0),
            ..MemoryPressure::default()
        };
        snapshot.io_stats.available = true;
        snapshot.network_brief.inventory_complete = true;
        snapshot.network_brief.rates_valid = true;
        snapshot.system.cpu.available = true;
        snapshot.system.cpu.usage = Some(crate::system::CpuUsage::default());
        snapshot.system.memory.available = true;
        snapshot.system.memory.total_kb = Some(1_000);
        snapshot.system.memory.available_kb = Some(900);
        for resource in [
            &mut snapshot.system.pressure.cpu,
            &mut snapshot.system.pressure.memory,
            &mut snapshot.system.pressure.io,
        ] {
            resource.available = true;
            resource.some = Some(crate::system::PsiLine::default());
        }
        snapshot.cgroup.available = true;
        snapshot.cgroup.version = crate::cgroup::CgroupVersion::V2;
        snapshot.cgroup.path = Some("/demo".to_string());
        for resource in [
            &mut snapshot.cgroup.pressure.cpu,
            &mut snapshot.cgroup.pressure.memory,
            &mut snapshot.cgroup.pressure.io,
        ] {
            resource.available = true;
            resource.some = Some(crate::system::PsiLine::default());
        }
        snapshot.process_extra.smaps_rollup = Some(crate::process_extra::SmapsRollup::default());
        snapshot.fd_inventory.available = true;
        snapshot.fd_inventory.complete = true;
        snapshot
    }

    #[test]
    fn fully_observed_snapshots_can_be_healthy() {
        let snapshot = fully_observed_snapshot();
        let insights = analyze(&snapshot, &[&snapshot], None);
        assert_eq!(health(&insights).severity, InsightSeverity::Good, "{insights:?}");
    }

    #[test]
    fn each_missing_source_prevents_a_healthy_verdict() {
        let complete = fully_observed_snapshot();
        let mut cases = Vec::new();

        let mut snapshot = complete.clone();
        snapshot.basic.cpu_valid = false;
        cases.push(("process CPU", snapshot));
        let mut snapshot = complete.clone();
        snapshot.memory_pressure.anon_kb = None;
        cases.push(("process memory", snapshot));
        let mut snapshot = complete.clone();
        snapshot.io_stats.available = false;
        cases.push(("process I/O", snapshot));
        let mut snapshot = complete.clone();
        snapshot.network_brief.rates_valid = false;
        cases.push(("network rates", snapshot));
        let mut snapshot = complete.clone();
        snapshot.system.cpu.available = false;
        cases.push(("system CPU", snapshot));
        let mut snapshot = complete.clone();
        snapshot.system.cpu.usage = None;
        cases.push(("system CPU rate", snapshot));
        let mut snapshot = complete.clone();
        snapshot.system.memory.available = false;
        cases.push(("system memory", snapshot));
        let mut snapshot = complete.clone();
        snapshot.system.memory.available_kb = None;
        cases.push(("system memory availability", snapshot));
        let mut snapshot = complete.clone();
        snapshot.system.pressure.cpu.some = None;
        cases.push(("CPU PSI", snapshot));
        let mut snapshot = complete.clone();
        snapshot.system.pressure.memory.available = false;
        cases.push(("memory PSI", snapshot));
        let mut snapshot = complete.clone();
        snapshot.system.pressure.io.some = None;
        cases.push(("I/O PSI", snapshot));
        let mut snapshot = complete.clone();
        snapshot.process_extra.smaps_rollup = None;
        cases.push(("smaps", snapshot));
        let mut snapshot = complete.clone();
        snapshot.fd_inventory.complete = false;
        cases.push(("descriptor inventory partial", snapshot));
        let mut snapshot = complete;
        snapshot.fd_inventory.available = false;
        cases.push(("descriptor", snapshot));

        for (name, snapshot) in cases {
            let insights = analyze(&snapshot, &[&snapshot], None);
            assert_ne!(health(&insights).severity, InsightSeverity::Good, "{name}");
            let visibility = insights
                .iter()
                .find(|insight| insight.title == "Visibility notes")
                .unwrap_or_else(|| panic!("missing visibility note for {name}: {insights:?}"));
            assert!(
                visibility.detail.to_ascii_lowercase().contains(&name.to_ascii_lowercase()),
                "{name} missing from {:?}",
                visibility.detail
            );
        }
    }

    #[test]
    fn detects_cpu_memory_and_descriptor_pressure() {
        let mut snapshot = snapshot();
        snapshot.system.cpu.usage = Some(crate::system::CpuUsage {
            busy: 9_600,
            iowait: 2_500,
            ..crate::system::CpuUsage::default()
        });
        snapshot.system.memory.available = true;
        snapshot.system.memory.total_kb = Some(1000);
        snapshot.system.memory.available_kb = Some(40);
        snapshot.system.memory.swap_total_kb = Some(100);
        snapshot.system.memory.swap_free_kb = Some(5);
        snapshot.fd_inventory = FdInventory {
            available: true,
            complete: true,
            total: 95,
            nofile: NoFileLimit { soft: LimitValue::Value(100), hard: LimitValue::Unlimited },
            ..FdInventory::default()
        };
        let insights = analyze(&snapshot, &[&snapshot], None);
        assert!(insights.iter().any(|insight| insight.title.contains("CPU")));
        assert!(insights.iter().any(|insight| insight.title.contains("memory")));
        assert!(insights.iter().any(|insight| insight.title.contains("descriptor limit")));
        assert_eq!(health(&insights).severity, InsightSeverity::Critical);
    }

    #[test]
    fn memory_growth_needs_enough_history_and_threshold() {
        let first = snapshot();
        let mut second = snapshot();
        second.memory_pressure.rss_kb = Some(40 * 1024);
        assert!(!analyze(&second, &[&first, &second], None)
            .iter()
            .any(|insight| insight.title == "RSS is trending upward"));
        let third = Snapshot {
            memory_pressure: MemoryPressure {
                rss_kb: Some(50 * 1024),
                ..MemoryPressure::default()
            },
            ..snapshot()
        };
        let history = [&first, &second, &third, &second, &third];
        assert!(analyze(&third, &history, None)
            .iter()
            .any(|insight| insight.title == "RSS is trending upward"));
    }

    #[test]
    fn timeline_events_capture_changes_without_duplicates() {
        let first = snapshot();
        let mut second = snapshot();
        second.captured_at = "12:00:01".to_string();
        second.thread_count = 3;
        second.network_brief = NetworkBrief { sockets_total: 2, ..NetworkBrief::default() };
        let events = timeline_events(&[&first, &second]);
        assert!(events.iter().any(|event| event.title == "Thread count changed"));
        assert!(events.iter().any(|event| event.title == "Socket count changed"));
    }

    #[test]
    fn missing_sources_are_notes_not_fabricated_health_failures() {
        let snapshot = Snapshot {
            basic: BasicInfo { pid: 1, cpu_valid: false, ..BasicInfo::default() },
            ..Snapshot::default()
        };
        let insights = analyze(&snapshot, &[&snapshot], None);
        assert!(insights.iter().any(|insight| insight.title == "Visibility notes"));
        assert!(!insights.iter().any(|insight| insight.severity == InsightSeverity::Critical));
        assert_ne!(health(&insights).severity, InsightSeverity::Good);
    }

    #[test]
    fn explicit_unavailable_io_remains_visible() {
        let mut snapshot = snapshot();
        snapshot.io_stats = IoStats::default();
        let insights = analyze(&snapshot, &[&snapshot], None);
        assert!(insights.iter().any(|insight| insight.title == "Process I/O is unavailable"));
    }
}
