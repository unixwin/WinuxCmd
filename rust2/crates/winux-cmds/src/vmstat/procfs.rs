//! Explicit procfs source, e.g. WINUX_VMSTAT_PROCFS=\\wsl.localhost\Ubuntu\proc.
//! Do not mix a guest's CPU or disk counters into a host snapshot.
use super::{DiskRow, Sample, SlabRow, Source};
use std::path::PathBuf;
pub(super) struct Procfs(pub PathBuf);

fn number(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|line| {
            let mut fields = line.split_whitespace();
            (fields.next()? == key).then(|| fields.next()?.parse().ok())?
        })
        .unwrap_or_default()
}

fn disk(line: &str) -> Option<DiskRow> {
    let mut fields = line.split_whitespace().skip(2);
    let name = fields.next()?.to_owned();
    let mut next = || fields.next()?.parse().ok();
    Some(DiskRow {
        name,
        reads: next()?,
        merged_reads: next()?,
        read_sectors: next()?,
        read_ms: next()?,
        writes: next()?,
        merged_writes: next()?,
        write_sectors: next()?,
        write_ms: next()?,
        in_progress: next()?,
        io_ms: next()?,
        weighted_ms: next()?,
    })
}

fn partition_name(name: &str) -> bool {
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
    base.len() != name.len()
        && (base.ends_with('p')
            && base
                .trim_end_matches('p')
                .ends_with(|c: char| c.is_ascii_digit())
            || ["sd", "vd", "xvd", "hd"]
                .iter()
                .any(|p| base.starts_with(p)))
}

impl Procfs {
    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.0.join(file)).unwrap_or_default()
    }
    fn rows(&self) -> Vec<DiskRow> {
        self.read("diskstats").lines().filter_map(disk).collect()
    }
}
impl Source for Procfs {
    fn validate_inputs(&self, files: &[&str]) -> Result<(), String> {
        for file in files {
            let path = self.0.join(file);
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(())
    }

    fn sample(&self) -> Sample {
        let stat = self.read("stat");
        let mem = self.read("meminfo");
        let vm = self.read("vmstat");
        let mut fields = stat
            .lines()
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .skip(1);
        let mut tick = || fields.next().and_then(|x| x.parse().ok()).unwrap_or(0);
        let mut s = Sample {
            cpu_user: tick(),
            cpu_nice: tick(),
            cpu_system: tick(),
            cpu_idle: tick(),
            cpu_wait: tick(),
            cpu_irq: tick(),
            cpu_softirq: tick(),
            cpu_steal: tick(),
            cpu_guest: tick(),
            cpu_guest_nice: tick(),
            interrupts: number(&stat, "intr"),
            ctx_switches: number(&stat, "ctxt"),
            boot_time: number(&stat, "btime"),
            procs_running: number(&stat, "procs_running"),
            procs_blocked: number(&stat, "procs_blocked"),
            uptime: self
                .read("uptime")
                .split_whitespace()
                .next()
                .and_then(|u| u.parse().ok())
                .unwrap_or(0.0),
            page_kib: match number(&self.read("self/smaps"), "KernelPageSize:") {
                0 => 4,
                n => n,
            },
            pgpgin: number(&vm, "pgpgin"),
            pgpgout: number(&vm, "pgpgout"),
            pswpin: number(&vm, "pswpin"),
            pswpout: number(&vm, "pswpout"),
            mem_total: number(&mem, "MemTotal:"),
            mem_free: number(&mem, "MemFree:"),
            mem_buffers: number(&mem, "Buffers:"),
            mem_cached: number(&mem, "Cached:") + number(&mem, "SReclaimable:"),
            mem_active: number(&mem, "Active:"),
            mem_inactive: number(&mem, "Inactive:"),
            swap_total: number(&mem, "SwapTotal:"),
            swap_free: number(&mem, "SwapFree:"),
            ..Default::default()
        };
        s.mem_used = s.mem_total.saturating_sub(number(&mem, "MemAvailable:"));
        s.swap_used = s.swap_total.saturating_sub(s.swap_free);
        s
    }
    fn disks(&self) -> Vec<DiskRow> {
        self.rows()
            .into_iter()
            .filter(|d| !partition_name(&d.name))
            .collect()
    }
    fn partition_count(&self) -> u64 {
        self.rows()
            .iter()
            .filter(|d| partition_name(&d.name))
            .count() as u64
    }
    fn partition(&self, name: &str) -> Option<DiskRow> {
        self.rows().into_iter().find(|d| d.name == name)
    }
    fn slabs(&self) -> Option<Vec<SlabRow>> {
        let text = std::fs::read_to_string(self.0.join("slabinfo")).ok()?;
        Some(
            text.lines()
                .filter_map(|line| {
                    let mut f = line.split_whitespace();
                    Some(SlabRow {
                        name: f.next()?.into(),
                        active: f.next()?.parse().ok()?,
                        total: f.next()?.parse().ok()?,
                        size: f.next()?.parse().ok()?,
                        pages: f.nth(1)?.parse().ok()?,
                    })
                })
                .collect(),
        )
    }
    fn forks(&self) -> u64 {
        number(&self.read("stat"), "processes")
    }
    fn sleep(&self, secs: u64) {
        std::thread::sleep(std::time::Duration::from_secs(secs))
    }
    fn now(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64
    }
    fn narrow_counters(&self) -> bool {
        false
    }
}
