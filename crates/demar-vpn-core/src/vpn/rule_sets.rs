//! Local `.srs` rule-sets — parity C# `RuleSets`.

use std::path::PathBuf;

use crate::app_log;
use crate::domain::vpn::plan::SingBoxConnectPlan;
use crate::domain::vpn::tags::SingBoxTags;
use crate::paths;

pub struct RuleSetsDir;

impl RuleSetsDir {
    pub fn path() -> PathBuf {
        paths::rule_sets_dir()
    }
}

pub fn path_for(tag: &str) -> PathBuf {
    paths::rule_sets_dir().join(format!("{tag}.srs"))
}

fn exists(tag: &str) -> bool {
    let p = path_for(tag);
    p.is_file() && std::fs::metadata(&p).map(|m| m.len() > 0).unwrap_or(false)
}

/// Drop missing rule-sets; return whether ads asset is usable.
pub fn prepare(plan: &mut SingBoxConnectPlan, want_ads: bool) -> bool {
    let ready: Vec<_> = plan
        .bypass_rule_sets
        .iter()
        .filter(|rs| {
            if exists(&rs.tag) {
                true
            } else {
                app_log::append(&format!("[vpn] rule-set missing: {}", rs.tag));
                false
            }
        })
        .cloned()
        .collect();
    *plan = plan.clone().with_bypass_rule_sets(ready);
    let ads = want_ads && exists(SingBoxTags::ADS_RULE_SET);
    if want_ads && !ads {
        app_log::append("[vpn] ads asset missing");
    }
    ads
}

pub fn path_string(tag: &str) -> String {
    path_for(tag).to_string_lossy().replace('/', "\\")
}

#[allow(dead_code)]
pub fn ensure_dir() -> PathBuf {
    let d = RuleSetsDir::path();
    let _ = std::fs::create_dir_all(&d);
    d
}
