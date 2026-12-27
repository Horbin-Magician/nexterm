use super::{Duration, Instant, Process, Sample, Usage, Uuid};
use crate::ops::printable;
use std::{collections::HashMap, fmt::Write};

#[derive(Debug, Default)]
pub(super) struct Counters {
    cpu: Option<(u64, u64)>,
    net: Option<(u64, u64)>,
}
fn cpu(line: &str) -> Option<(u64, u64)> {
    let mut v = line.split_whitespace();
    if v.next()? != "cpu" {
        return None;
    }
    // guest and guest_nice have already been accounted for.
    let fields = v
        .take(8)
        .map(str::parse::<u64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let total = fields.iter().try_fold(0u64, |n, x| n.checked_add(*x))?;
    let idle = fields.get(3)?.checked_add(*fields.get(4).unwrap_or(&0))?;
    Some((total, idle))
}
fn usage(total: Option<u64>, free: Option<u64>) -> Option<Usage> {
    Some(Usage {
        total: total?,
        used: total?.checked_sub(free?)?,
    })
}
fn kib(s: &str) -> Option<u64> {
    s.parse::<u64>().ok()?.checked_mul(1024)
}
fn filesystem(line: &str, mount: &str) -> Option<Usage> {
    let mut fields = line.split_whitespace().rev();
    if fields.next()? != mount {
        return None;
    }
    fields.next()?;
    fields.next()?;
    let used = kib(fields.next()?)?;
    let total = kib(fields.next()?)?;
    (used <= total && total > 0).then_some(Usage { total, used })
}
fn load(line: &str) -> Option<[f64; 3]> {
    let mut nums = line
        .split_whitespace()
        .map(|v| v.parse::<f64>().ok().filter(|x| x.is_finite() && *x >= 0.));
    Some([nums.next()??, nums.next()??, nums.next()??])
}
fn network(current: (u64, u64), row: &str) -> Option<(u64, u64)> {
    let (name, v) = row.rsplit_once(':')?;
    if name.trim() == "lo" {
        return Some(current);
    }
    let mut parts = v.split_whitespace();
    Some((
        current.0.checked_add(parts.next()?.parse().ok()?)?,
        current.1.checked_add(parts.nth(7)?.parse().ok()?)?,
    ))
}
fn human(raw: &str) -> String {
    printable(raw.as_bytes())
        .chars()
        .filter(|c| !c.is_control())
        .take(160)
        .collect()
}
fn process(line: &str, page: Option<u64>) -> Option<Process> {
    let (id, tail) = line.split_once(" (")?;
    let (name, body) = tail.rsplit_once(") ")?;
    if name.is_empty() || name.len() > 256 {
        return None;
    }
    let pid = id.parse::<u32>().ok().filter(|pid| *pid != 0)?;
    // Field 3 (state) is now offset zero. Names can contain spaces and ')'.
    let fields = body.split_whitespace().take(22).collect::<Vec<_>>();
    if fields.len() != 22 {
        return None;
    }
    let birth = fields[19].parse().ok()?;
    let ticks = fields[11]
        .parse::<u64>()
        .ok()?
        .checked_add(fields[12].parse().ok()?)?;
    let memory = fields[21]
        .parse::<u64>()
        .ok()
        .and_then(|rss| rss.checked_mul(page?));
    let mut name_hex = String::new();
    for b in name.bytes() {
        write!(name_hex, "{b:02x}").ok()?;
    }
    Some(Process {
        pid,
        birth,
        ticks,
        name: human(name),
        name_hex,
        memory,
        cpu: None,
    })
}

pub(super) fn snapshot(
    input: &[u8],
    last: Option<&Sample>,
    latency: Duration,
) -> Result<Sample, &'static str> {
    let instant = Instant::now();
    let text = String::from_utf8_lossy(input);
    let mut rows = text.lines().skip_while(|v| *v != "NEXTERM/1");
    rows.next().ok_or(i18n::t("采集数据无效"))?;
    let mut complete = false;
    let (mut mem, mut available, mut swap, mut swap_free) = (None, None, None, None);
    let mut basis = Counters::default();
    let (mut net, mut have_net) = (Some((0, 0)), false);
    let (mut uptime, mut kernel, mut os, mut boot, mut loads, mut disk, mut page) =
        (None, None, None, None, None, None, None);
    let mut temporary = None;
    let mut processes = vec![];
    let mut partial = false;
    for row in rows {
        if row == "END" {
            complete = true;
            break;
        }
        if row == "MORE" {
            partial = true;
            continue;
        }
        let Some((tag, line)) = row.split_once(' ') else {
            continue;
        };
        match tag {
            "BOOT" => boot = Uuid::parse_str(line).ok().filter(|id| !id.is_nil()),
            "CPU" => basis.cpu = cpu(line),
            "NET" => {
                net = net.and_then(|pair| network(pair, line));
                have_net = true;
            }
            "LOAD" => loads = load(line),
            "ROOT" => {
                disk = disk.or_else(|| filesystem(line, "/"));
                temporary = temporary.or_else(|| filesystem(line, "/tmp"));
            }
            "PAGE" => page = line.parse().ok(),
            "PAGE_KB" if page.is_none() => page = kib(line),
            "KERNEL" => kernel = Some(human(line)),
            "OS" => {
                os = line
                    .strip_prefix("PRETTY_NAME=")
                    .map(|s| human(s.trim_matches(['\'', '"'])))
            }
            "UPTIME" => {
                uptime = line
                    .split_whitespace()
                    .next()
                    .and_then(|s| Duration::try_from_secs_f64(s.parse().ok()?).ok())
            }
            "MEM" => {
                let mut v = line.split_whitespace();
                let label = v.next();
                let n = v.next().and_then(kib);
                if v.next() != Some("kB") {
                    continue;
                }
                match label {
                    Some("MemTotal:") => mem = n,
                    Some("MemAvailable:") => available = n,
                    Some("SwapTotal:") => swap = n,
                    Some("SwapFree:") => swap_free = n,
                    _ => (),
                }
            }
            "P" => {
                if processes.len() < 4096
                    && let Some(p) = process(line, page)
                {
                    processes.push(p);
                } else {
                    partial = true;
                }
            }
            _ => (),
        }
    }
    if !complete {
        return Err(i18n::t("采集未完成"));
    }
    if have_net {
        basis.net = net;
    }
    let mut busy = None;
    let mut network_rate = None;
    if let Some(old) = last.filter(|old| old.boot == boot) {
        if let (Some((total, idle)), Some((prev, was))) = (basis.cpu, old.basis.cpu)
            && let Some(delta) = total.checked_sub(prev).filter(|v| *v > 0)
            && let Some(idle) = idle.checked_sub(was).filter(|v| *v <= delta)
        {
            busy = Some((delta - idle) as f64 * 100. / delta as f64);
            let map = old
                .processes
                .iter()
                .map(|p| ((p.pid, p.birth), p.ticks))
                .collect::<HashMap<_, _>>();
            for p in &mut processes {
                p.cpu = map
                    .get(&(p.pid, p.birth))
                    .and_then(|v| p.ticks.checked_sub(*v))
                    .map(|ticks| (100. * ticks as f64 / delta as f64).min(100.));
            }
        }
        if let (Some((rx, tx)), Some((before_rx, before_tx))) = (basis.net, old.basis.net)
            && let Some(received) = rx.checked_sub(before_rx)
            && let Some(sent) = tx.checked_sub(before_tx)
            && let Some(dt) = uptime
                .and_then(|t| t.checked_sub(old.uptime?))
                .filter(|d| !d.is_zero())
        {
            network_rate = Some((
                received as f64 / dt.as_secs_f64(),
                sent as f64 / dt.as_secs_f64(),
            ));
        }
    }
    let t = time::OffsetDateTime::now_utc();
    let timestamp = format!("{:02}:{:02}:{:02} UTC", t.hour(), t.minute(), t.second());
    Ok(Sample {
        timestamp,
        instant,
        latency,
        boot,
        cpu: busy,
        network: network_rate,
        os,
        kernel,
        root: disk,
        temporary,
        load: loads,
        uptime,
        memory: usage(mem, available),
        swap: usage(swap, swap_free),
        basis,
        processes,
        partial,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::metrics::Sort;
    const FIRST: &str = "NEXTERM/1
CPU cpu 100 3 10 50 5 1 2 3 99 0
UPTIME 12.55 3.5
LOAD 0.4 0.5 0.3 1/5 230
MEM MemTotal: 12000 kB
MEM MemAvailable: 6000 kB
MEM SwapFree: 0 kB
MEM SwapTotal: 0 kB
NET lo: 192938 0 0 0 0 0 0 0 232323 0 0 0 0 0 0 0
NET eth0: 80 0 0 0 0 0 0 0 50 0 0 0 0 0 0 0
ROOT /dev/disk 8192 4096 2048 65% /
PAGE 4096
P 14 (two ) words) S 1 0 0 0 0 0 0 0 0 0 12 1 0 0 0 0 1 0 312 0 512
END\n";
    fn sample(s: &str, old: Option<&Sample>) -> Sample {
        snapshot(s.as_bytes(), old, Duration::from_millis(45)).unwrap()
    }
    #[test]
    fn rates_exclude_guest_and_loopback_and_reject_recycled_pids() {
        let old = sample(FIRST, None);
        assert_eq!(old.cpu, None);
        assert_eq!(old.memory.unwrap().used, 6000 * 1024);
        assert_eq!(old.root.unwrap().used, 4096 * 1024);
        assert_eq!(old.swap.unwrap().total, 0);
        let next = FIRST
            .replace("100 3 10 50", "175 3 10 75")
            .replace("99 0", "165 0")
            .replace("12.55", "14.55")
            .replace("80 0", "120 0")
            .replace("50 0", "114 0")
            .replace("12 1 0", "27 1 0");
        let s = sample(&next, Some(&old));
        assert_eq!(s.cpu, Some(75.0));
        assert_eq!(s.network, Some((20., 32.)));
        assert_eq!(
            s.matching("cpu>10", Sort::Cpu, true)[0].name(),
            "two ) words"
        );
        assert_eq!(
            s.matching("mem>1", Sort::Memory, false)[0].memory(),
            Some(2 * 1024 * 1024)
        );
        let reused = sample(&next.replace("312 0", "489 0"), Some(&old));
        assert_eq!(reused.processes[0].cpu, None);
    }
    #[test]
    fn missing_or_overflowed_counters_are_unknown() {
        let s = sample(
            "NEXTERM/1\nCPU cpu 18446744073709551615 3 0 0\nMEM MemTotal: 123 kB\nLOAD NaN 5 4\nP fake\nEND\n",
            None,
        );
        assert!(
            s.memory.is_none()
                && s.cpu.is_none()
                && s.load.is_none()
                && s.partial
                && s.processes.is_empty()
        );
        assert!(snapshot(b"NEXTERM/1\n", None, Duration::ZERO).is_err());
    }
}
