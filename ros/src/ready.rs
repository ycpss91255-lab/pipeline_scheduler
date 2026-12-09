use std::ffi::OsString;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use rclrs::Node;

pub const DIR_ENV: &str = "ROS_NODE_READY_DIR";
pub const DEFAULT_DIR: &str = "/tmp/ros_node_ready";

pub fn ready_dir() -> PathBuf {
    dir_from(std::env::var_os(DIR_ENV))
}

fn dir_from(env: Option<OsString>) -> PathBuf {
    match env {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(DEFAULT_DIR),
    }
}

pub fn file_name(node_full_name: &str) -> Option<String> {
    let name = node_full_name.strip_prefix('/').unwrap_or(node_full_name);
    if name.is_empty() {
        return None;
    }
    Some(name.replace('/', "."))
}

pub fn ready_file(node_full_name: &str) -> Option<PathBuf> {
    file_name(node_full_name).map(|n| ready_dir().join(n))
}

pub fn is_ready(ready_file: &Path) -> bool {
    let Ok(content) = fs::read_to_string(ready_file) else {
        return false;
    };
    let fields: Vec<&str> = content.split_whitespace().collect();
    let [pid, start] = fields.as_slice() else {
        return false;
    };
    let (Ok(pid), Ok(start)) = (pid.parse::<u32>(), start.parse::<u64>()) else {
        return false;
    };
    live_starttime(pid) == Some(start)
}

fn content(pid: u32) -> io::Result<String> {
    let start = live_starttime(pid).ok_or_else(|| {
        io::Error::new(ErrorKind::NotFound, format!("no start time for PID {pid}"))
    })?;
    Ok(format!("{pid} {start}\n"))
}

fn live_starttime(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (state, start) = parse_stat(&stat)?;
    (state != 'Z' && state != 'X').then_some(start)
}

fn parse_stat(stat: &str) -> Option<(char, u64)> {
    let rest = &stat[stat.rfind(')')? + 1..];
    let mut fields = rest.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let start = fields.nth(18)?.parse().ok()?;
    Some((state, start))
}

#[derive(Debug)]
pub struct Readiness {
    path: PathBuf,
    written: bool,
}

impl Readiness {
    pub fn begin(node: &Node) -> io::Result<Self> {
        let fqn = node.fully_qualified_name();
        let path = ready_file(&fqn)
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, format!("node name '{fqn}'")))?;
        Self::at(path)
    }

    pub fn at(path: PathBuf) -> io::Result<Self> {
        remove(&path)?;
        Ok(Self {
            path,
            written: false,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn ready(&mut self) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let pid = std::process::id();
        let mut tmp = self.path.clone().into_os_string();
        tmp.push(format!(".{pid}.tmp"));
        fs::write(&tmp, content(pid)?)?;
        self.written = true;
        fs::rename(&tmp, &self.path).inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
    }

    pub fn finish(mut self) -> io::Result<()> {
        self.written = false;
        remove(&self.path)
    }
}

impl Drop for Readiness {
    fn drop(&mut self) {
        if self.written {
            let _ = remove(&self.path);
        }
    }
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_name_rule() {
        assert_eq!(file_name("/t/ros_node").as_deref(), Some("t.ros_node"));
        assert_eq!(file_name("/ros_node").as_deref(), Some("ros_node"));
        assert_eq!(file_name("a/b/c").as_deref(), Some("a.b.c"));
        assert_eq!(file_name("/"), None);
        assert_eq!(file_name(""), None);
    }

    #[test]
    fn dir_env_or_default() {
        assert_eq!(dir_from(None), PathBuf::from(DEFAULT_DIR));
        assert_eq!(dir_from(Some("".into())), PathBuf::from(DEFAULT_DIR));
        assert_eq!(dir_from(Some("/r".into())), PathBuf::from("/r"));
    }

    #[test]
    fn own_pid_is_alive_pid_zero_is_not() {
        assert!(live_starttime(std::process::id()).is_some());
        assert!(live_starttime(0).is_none());
    }

    #[test]
    fn stat_fields_are_counted_after_the_last_paren() {
        let tail = "S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 424242 20 21";
        assert_eq!(
            parse_stat(&format!("7 (a b) c)) {tail}")),
            Some(('S', 424242))
        );
        assert_eq!(parse_stat(&format!("7 (x) {tail}")), Some(('S', 424242)));
        assert_eq!(parse_stat("7 (x) S 1 2"), None);
        assert_eq!(parse_stat("no paren"), None);
    }
}
