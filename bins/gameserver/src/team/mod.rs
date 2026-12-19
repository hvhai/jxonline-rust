//! Party (Tổ đội) rules, copied from the original `KPlayerTeam.cpp` / `KPlayer.cpp`.
//!
//! This module holds only party state and rules. It does not touch `World`, roles or sockets:
//! every operation returns [`Effect`]s that the caller applies (send a line, change `cur_camp`,
//! send a party snapshot). Players are keyed by account name; the protocol id is `fnv1a(account)`.
//!
//! Spec: docs/spec/to-doi-party-spec.md (R1-R5, R7).
//!
//! `share`: kill EXP split (R6). `glue`: roles, protocol commands, tick and disconnect.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// FNV-1a 32-bit: protocol id of a player account, same hash the client already uses.
pub fn fnv1a(s: &str) -> u32 {
    let mut hash: u32 = 2166136261;
    for b in s.as_bytes() {
        hash ^= *b as u32;
        hash = hash.wrapping_mul(16777619);
    }
    hash
}

mod glue;
mod share;

pub use glue::*;
pub use share::*;

/// What the last party snapshot showed: leader member cap and (account, level, world) of each person.
type Signature = (usize, Vec<(String, i32, i32)>);

/// `MAX_TEAM_MEMBER` in `GameDataDef.h`: members, leader not included.
pub const MAX_TEAM_MEMBER: usize = 7;

/// Least time between two invites of one inviter. Stops invite spam on nearby players.
pub const INVITE_INTERVAL: Duration = Duration::from_secs(1);

/// Camp value of `camp_begin` (newbie camp).
pub const CAMP_NEWBIE: i32 = 0;

/// What the party rules need to know about one player.
#[derive(Clone, Debug)]
pub struct Facts {
    pub name: String,
    /// Base camp (`RoleData.camp`).
    pub camp: i32,
    /// Members this player can lead (`PlayerTables::lead_member_count(lead_level)`).
    pub lead_cap: i32,
}

/// One change the caller must apply after a party operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Send one protocol line (no trailing newline) to this account.
    Line(String, String),
    /// Set `cur_camp` of this account to the given camp.
    SetCamp(String, i32),
    /// Set `cur_camp` back to the account's own `camp` (RestoreCurrentCamp).
    RestoreCamp(String),
    /// Send the full party snapshot to every person of this party.
    Snapshot(u32),
    /// Send `team_none` to this account.
    NoTeam(String),
}

/// A refused party operation: `code` goes into `fail <code>`, `text` is the Vietnamese message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamError {
    pub code: &'static str,
    pub text: String,
}

fn err(code: &'static str, text: impl Into<String>) -> TeamError {
    TeamError { code, text: text.into() }
}

#[derive(Clone, Debug)]
pub struct Team {
    pub id: u32,
    pub leader: String,
    /// Members in join order (leader not included).
    pub members: Vec<String>,
    /// Ring of the last invites (`m_nInviteList`, size `MAX_TEAM_MEMBER`).
    invites: [Option<String>; MAX_TEAM_MEMBER],
    invite_pos: usize,
}

impl Team {
    /// Leader first, then members in join order.
    pub fn people(&self) -> Vec<String> {
        let mut v = Vec::with_capacity(self.members.len() + 1);
        v.push(self.leader.clone());
        v.extend(self.members.iter().cloned());
        v
    }

    fn has_invite(&self, acct: &str) -> bool {
        self.invites.iter().flatten().any(|a| a == acct)
    }

    fn drop_invite(&mut self, acct: &str) {
        for slot in self.invites.iter_mut() {
            if slot.as_deref() == Some(acct) {
                *slot = None;
            }
        }
    }
}

#[derive(Default)]
pub struct TeamManager {
    next_id: u32,
    pub teams: Vec<Team>,
    /// Last snapshot content per party: leader cap and (account, level, world) of each person.
    /// A change triggers a new snapshot.
    sigs: HashMap<u32, Signature>,
    /// Time of the last accepted `team_invite` per inviter ([`INVITE_INTERVAL`]).
    last_invite: HashMap<String, Instant>,
}

/// Protocol name: spaces become `_`, as in `trade.rs`.
pub fn wire_name(s: &str) -> String {
    s.replace(' ', "_").replace(['\r', '\n'], "_")
}

/// Member cap of a leader: `min(MAX_TEAM_MEMBER, lead_cap)` (KTeam::CalcCaptainPower + CheckFull).
pub fn member_cap(leader: &Facts) -> usize {
    (leader.lead_cap.max(0) as usize).min(MAX_TEAM_MEMBER)
}

impl TeamManager {
    #[cfg(test)]
    pub fn make_for_test(&mut self, leader: &str, members: &[&str]) {
        self.teams.push(Team {
            id: 1,
            leader: leader.into(),
            members: members.iter().map(|m| m.to_string()).collect(),
            invites: Default::default(),
            invite_pos: 0,
        });
    }

    pub fn team_of(&self, acct: &str) -> Option<&Team> {
        self.teams.iter().find(|t| t.leader == acct || t.members.iter().any(|m| m == acct))
    }

    pub fn team_by_id(&self, id: u32) -> Option<&Team> {
        self.teams.iter().find(|t| t.id == id)
    }

    fn index_of(&self, acct: &str) -> Option<usize> {
        self.teams.iter().position(|t| t.leader == acct || t.members.iter().any(|m| m == acct))
    }

    fn led_by(&self, leader: &str) -> Result<usize, TeamError> {
        self.teams
            .iter()
            .position(|t| t.leader == leader)
            .ok_or_else(|| err("team_not_leader", "Chỉ đội trưởng mới làm được việc này."))
    }

    fn alloc_id(&mut self) -> u32 {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.next_id
    }

    /// `team_invite`: creates the party when the inviter has none (UiGame.cpp ACTION_INVITETEAM),
    /// then records the invite and asks the target (KPlayerTeam::InviteAdd).
    pub fn invite(
        &mut self,
        inviter: &str,
        target: &str,
        facts: &dyn Fn(&str) -> Option<Facts>,
    ) -> Result<Vec<Effect>, TeamError> {
        if inviter == target {
            return Err(err("team_self", "Không thể tự mời chính mình."));
        }
        let no_target = || err("no_target", "Không tìm thấy người chơi đó.");
        let inviter_facts = facts(inviter).ok_or_else(no_target)?;
        let target_facts = facts(target).ok_or_else(no_target)?;
        let full = || err("team_full", "Đội ngũ đã đủ người.");
        let mut fx = Vec::new();
        let idx = match self.index_of(inviter) {
            Some(i) => {
                let t = &self.teams[i];
                if t.leader != inviter {
                    return Err(err("team_not_leader", "Chỉ đội trưởng mới có thể mời người vào nhóm."));
                }
                if t.members.iter().any(|m| m == target) {
                    return Err(err("team_already", format!("[{}] đã ở trong đội ngũ.", target_facts.name)));
                }
                if t.members.len() >= member_cap(&inviter_facts) {
                    return Err(full());
                }
                i
            }
            None => {
                if member_cap(&inviter_facts) == 0 {
                    return Err(full());
                }
                // KPlayerTeam::CreateTeam: the new leader keeps the own camp.
                let id = self.alloc_id();
                self.teams.push(Team {
                    id,
                    leader: inviter.to_string(),
                    members: Vec::new(),
                    invites: Default::default(),
                    invite_pos: 0,
                });
                fx.push(Effect::RestoreCamp(inviter.to_string()));
                fx.push(Effect::Snapshot(id));
                self.teams.len() - 1
            }
        };
        let t = &mut self.teams[idx];
        t.drop_invite(target);
        t.invites[t.invite_pos] = Some(target.to_string());
        t.invite_pos = (t.invite_pos + 1) % MAX_TEAM_MEMBER;
        fx.push(Effect::Line(
            target.to_string(),
            format!("team_invited {} {}", fnv1a(inviter), wire_name(&inviter_facts.name)),
        ));
        fx.push(Effect::Line(
            inviter.to_string(),
            format!("msg Đã gửi lời mời vào nhóm tới [{}].", target_facts.name),
        ));
        Ok(fx)
    }

    /// `team_reply`: the target answers the invite of `leader` (KPlayerTeam::GetInviteReply).
    pub fn reply(
        &mut self,
        target: &str,
        leader: &str,
        accept: bool,
        facts: &dyn Fn(&str) -> Option<Facts>,
    ) -> Result<Vec<Effect>, TeamError> {
        let no_invite = || err("team_no_invite", "Lời mời vào nhóm không còn hiệu lực.");
        let idx = self
            .teams
            .iter()
            .position(|t| t.leader == leader && t.has_invite(target))
            .ok_or_else(no_invite)?;
        let target_facts = facts(target).ok_or_else(no_invite)?;
        let leader_facts = facts(leader).ok_or_else(no_invite)?;
        if !accept {
            self.teams[idx].drop_invite(target);
            return Ok(vec![Effect::Line(
                leader.to_string(),
                format!("msg [{}] từ chối lời mời vào nhóm.", target_facts.name),
            )]);
        }
        let team_id = self.teams[idx].id;
        if self.teams[idx].members.len() >= member_cap(&leader_facts) {
            return Err(err("team_full", "Đội ngũ đã đủ người."));
        }
        // KTeam::CheckAddCondition.
        if target_facts.camp != CAMP_NEWBIE && leader_facts.camp == CAMP_NEWBIE {
            return Err(err("team_camp", "Không thể gia nhập đội ngũ của người mới nhập giang hồ."));
        }
        let mut fx = Vec::new();
        // Auto-leave the old party (may dismiss it when the target leads it).
        if self.index_of(target).is_some() {
            fx.extend(self.leave(target, facts));
        }
        let idx = self.teams.iter().position(|t| t.id == team_id).ok_or_else(no_invite)?;
        let t = &mut self.teams[idx];
        t.drop_invite(target);
        let joined = format!("msg [{}] đã gia nhập đội ngũ.", target_facts.name);
        for p in t.people() {
            fx.push(Effect::Line(p, joined.clone()));
        }
        t.members.push(target.to_string());
        fx.push(Effect::SetCamp(target.to_string(), leader_facts.camp));
        fx.push(Effect::Line(
            target.to_string(),
            format!("msg Bạn đã gia nhập đội ngũ của [{}].", leader_facts.name),
        ));
        fx.push(Effect::Snapshot(team_id));
        Ok(fx)
    }

    /// `team_leave` or disconnect (KPlayer::LeaveTeam + KTeam::DeleteMember). The leader leaving dismisses.
    pub fn leave(&mut self, acct: &str, facts: &dyn Fn(&str) -> Option<Facts>) -> Vec<Effect> {
        let Some(idx) = self.index_of(acct) else {
            return Vec::new();
        };
        if self.teams[idx].leader == acct {
            return self.dismiss_at(idx);
        }
        let name = facts(acct).map(|f| f.name).unwrap_or_else(|| acct.to_string());
        let t = &mut self.teams[idx];
        t.members.retain(|m| m != acct);
        let mut fx = vec![
            Effect::RestoreCamp(acct.to_string()),
            Effect::NoTeam(acct.to_string()),
            Effect::Line(acct.to_string(), "msg Bạn đã rời khỏi đội ngũ.".to_string()),
        ];
        let left = format!("msg [{name}] đã rời khỏi đội ngũ.");
        for p in t.people() {
            fx.push(Effect::Line(p, left.clone()));
        }
        fx.push(Effect::Snapshot(t.id));
        fx
    }

    fn dismiss_at(&mut self, idx: usize) -> Vec<Effect> {
        let t = self.teams.remove(idx);
        let mut fx = Vec::new();
        for p in t.people() {
            fx.push(Effect::Line(p.clone(), "msg Đội ngũ đã giải tán.".to_string()));
            fx.push(Effect::RestoreCamp(p.clone()));
            fx.push(Effect::NoTeam(p));
        }
        fx
    }

    /// `team_dismiss` (KPlayer::TeamDismiss).
    pub fn dismiss(&mut self, leader: &str) -> Result<Vec<Effect>, TeamError> {
        let idx = self.led_by(leader)?;
        Ok(self.dismiss_at(idx))
    }

    /// `team_kick` (KPlayer::TeamKickOne).
    pub fn kick(
        &mut self,
        leader: &str,
        target: &str,
        facts: &dyn Fn(&str) -> Option<Facts>,
    ) -> Result<Vec<Effect>, TeamError> {
        let idx = self.led_by(leader)?;
        let t = &mut self.teams[idx];
        if !t.members.iter().any(|m| m == target) {
            return Err(err("team_not_member", "Người này không ở trong đội ngũ."));
        }
        let name = facts(target).map(|f| f.name).unwrap_or_else(|| target.to_string());
        let msg = format!("msg [{name}] bị trục xuất khỏi đội ngũ.");
        let mut fx = vec![Effect::Line(target.to_string(), msg.clone())];
        t.members.retain(|m| m != target);
        for p in t.people() {
            fx.push(Effect::Line(p, msg.clone()));
        }
        fx.push(Effect::RestoreCamp(target.to_string()));
        fx.push(Effect::NoTeam(target.to_string()));
        fx.push(Effect::Snapshot(t.id));
        Ok(fx)
    }

    /// `team_captain` (KPlayer::TeamChangeCaptain).
    pub fn change_leader(
        &mut self,
        leader: &str,
        target: &str,
        facts: &dyn Fn(&str) -> Option<Facts>,
    ) -> Result<Vec<Effect>, TeamError> {
        let idx = self.led_by(leader)?;
        let Some(slot) = self.teams[idx].members.iter().position(|m| m == target) else {
            return Err(err("team_not_member", "Người này không ở trong đội ngũ."));
        };
        let no_target = || err("no_target", "Không tìm thấy người chơi đó.");
        let leader_facts = facts(leader).ok_or_else(no_target)?;
        let target_facts = facts(target).ok_or_else(no_target)?;
        if target_facts.camp == CAMP_NEWBIE && leader_facts.camp != CAMP_NEWBIE {
            return Err(err("team_camp", "Không thể giao quyền đội trưởng cho người mới nhập giang hồ."));
        }
        let t = &mut self.teams[idx];
        if t.members.len() > member_cap(&target_facts) {
            return Err(err(
                "team_cap_low",
                format!("[{}] không đủ thống lĩnh để làm đội trưởng.", target_facts.name),
            ));
        }
        t.members[slot] = leader.to_string();
        t.leader = target.to_string();
        t.invites = Default::default();
        t.invite_pos = 0;
        let mut fx = vec![Effect::RestoreCamp(target.to_string())];
        for m in &t.members {
            fx.push(Effect::SetCamp(m.clone(), target_facts.camp));
        }
        let msg = format!("msg [{}] trở thành đội trưởng.", target_facts.name);
        for p in t.people() {
            fx.push(Effect::Line(p, msg.clone()));
        }
        fx.push(Effect::Snapshot(t.id));
        Ok(fx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn world(entries: &[(&str, i32, i32)]) -> HashMap<String, Facts> {
        entries
            .iter()
            .map(|&(acct, camp, lead_cap)| {
                (acct.to_string(), Facts { name: format!("N {acct}"), camp, lead_cap })
            })
            .collect()
    }

    fn lookup(w: &HashMap<String, Facts>) -> impl Fn(&str) -> Option<Facts> + '_ {
        move |a| w.get(a).cloned()
    }

    fn lines_to<'a>(effects: &'a [Effect], acct: &str) -> Vec<&'a str> {
        effects
            .iter()
            .filter_map(|e| match e {
                Effect::Line(a, l) if a == acct => Some(l.as_str()),
                _ => None,
            })
            .collect()
    }

    /// Party of `a` (leader) and `b`.
    fn party_ab(m: &mut TeamManager, w: &HashMap<String, Facts>) -> u32 {
        m.invite("a", "b", &lookup(w)).unwrap();
        m.reply("b", "a", true, &lookup(w)).unwrap();
        m.team_of("a").unwrap().id
    }

    #[test]
    fn first_invite_creates_party_and_asks_target() {
        let w = world(&[("a", 1, 3), ("b", 1, 3)]);
        let mut m = TeamManager::default();
        let fx = m.invite("a", "b", &lookup(&w)).unwrap();
        let t = m.team_of("a").expect("party created");
        assert_eq!(t.leader, "a");
        assert!(t.members.is_empty());
        assert!(m.team_of("b").is_none());
        assert!(fx.contains(&Effect::RestoreCamp("a".into())));
        assert!(fx.contains(&Effect::Snapshot(t.id)));
        assert_eq!(lines_to(&fx, "b"), vec![format!("team_invited {} N_a", fnv1a("a")).as_str()]);
    }

    #[test]
    fn invite_rejects_self_member_and_non_leader() {
        let w = world(&[("a", 1, 3), ("b", 1, 3), ("c", 1, 3)]);
        let mut m = TeamManager::default();
        assert_eq!(m.invite("a", "a", &lookup(&w)).unwrap_err().code, "team_self");
        assert!(m.team_of("a").is_none(), "failed invite must not create a party");
        party_ab(&mut m, &w);
        assert_eq!(m.invite("a", "b", &lookup(&w)).unwrap_err().code, "team_already");
        assert_eq!(m.invite("b", "c", &lookup(&w)).unwrap_err().code, "team_not_leader");
        assert_eq!(m.invite("a", "zz", &lookup(&w)).unwrap_err().code, "no_target");
    }

    #[test]
    fn full_party_rejects_invite_and_accept() {
        // Lead cap 1: one member only.
        let w = world(&[("a", 1, 1), ("b", 1, 3), ("c", 1, 3)]);
        let mut m = TeamManager::default();
        m.invite("a", "b", &lookup(&w)).unwrap();
        m.invite("a", "c", &lookup(&w)).unwrap();
        m.reply("b", "a", true, &lookup(&w)).unwrap();
        assert_eq!(m.reply("c", "a", true, &lookup(&w)).unwrap_err().code, "team_full");
        assert_eq!(m.invite("a", "c", &lookup(&w)).unwrap_err().code, "team_full");
    }

    #[test]
    fn member_cap_never_exceeds_seven() {
        let f = Facts { name: "x".into(), camp: 1, lead_cap: 99 };
        assert_eq!(member_cap(&f), MAX_TEAM_MEMBER);
        let f = Facts { lead_cap: 3, ..f };
        assert_eq!(member_cap(&f), 3);
    }

    #[test]
    fn decline_tells_leader_and_drops_invite() {
        let w = world(&[("a", 1, 3), ("b", 1, 3)]);
        let mut m = TeamManager::default();
        m.invite("a", "b", &lookup(&w)).unwrap();
        let fx = m.reply("b", "a", false, &lookup(&w)).unwrap();
        assert_eq!(lines_to(&fx, "a"), vec!["msg [N b] từ chối lời mời vào nhóm."]);
        assert!(m.team_of("b").is_none());
        assert_eq!(m.reply("b", "a", true, &lookup(&w)).unwrap_err().code, "team_no_invite");
    }

    #[test]
    fn accept_joins_and_sets_member_camp_to_leader_camp() {
        let w = world(&[("a", 2, 3), ("b", 3, 3)]);
        let mut m = TeamManager::default();
        m.invite("a", "b", &lookup(&w)).unwrap();
        let fx = m.reply("b", "a", true, &lookup(&w)).unwrap();
        let t = m.team_of("b").unwrap();
        assert_eq!(t.people(), vec!["a".to_string(), "b".to_string()]);
        assert!(fx.contains(&Effect::SetCamp("b".into(), 2)));
        assert!(fx.contains(&Effect::Snapshot(t.id)));
        // Accept without a pending invite fails.
        assert_eq!(m.reply("b", "a", true, &lookup(&w)).unwrap_err().code, "team_no_invite");
    }

    #[test]
    fn accept_leaves_old_party_first() {
        let w = world(&[("a", 1, 3), ("b", 1, 3), ("c", 1, 3), ("d", 1, 3)]);
        let mut m = TeamManager::default();
        // c leads a party with d.
        m.invite("c", "d", &lookup(&w)).unwrap();
        m.reply("d", "c", true, &lookup(&w)).unwrap();
        let old = m.team_of("c").unwrap().id;
        // d accepts an invite from a: d leaves c's party.
        m.invite("a", "d", &lookup(&w)).unwrap();
        let fx = m.reply("d", "a", true, &lookup(&w)).unwrap();
        assert_eq!(m.team_of("d").unwrap().leader, "a");
        assert!(m.team_by_id(old).unwrap().members.is_empty());
        assert!(fx.contains(&Effect::Snapshot(old)));
        // Leader c accepts an invite from a: c's party is dismissed.
        m.invite("a", "c", &lookup(&w)).unwrap();
        m.reply("c", "a", true, &lookup(&w)).unwrap();
        assert!(m.team_by_id(old).is_none());
        assert_eq!(m.team_of("a").unwrap().people().len(), 3);
    }

    #[test]
    fn newbie_leader_rejects_non_newbie_join() {
        let w = world(&[("a", CAMP_NEWBIE, 3), ("b", 1, 3), ("c", CAMP_NEWBIE, 3)]);
        let mut m = TeamManager::default();
        m.invite("a", "b", &lookup(&w)).unwrap();
        let e = m.reply("b", "a", true, &lookup(&w)).unwrap_err();
        assert_eq!(e.code, "team_camp");
        assert_eq!(e.text, "Không thể gia nhập đội ngũ của người mới nhập giang hồ.");
        // Newbie into newbie is fine.
        m.invite("a", "c", &lookup(&w)).unwrap();
        m.reply("c", "a", true, &lookup(&w)).unwrap();
        // Non-newbie leader can take a newbie member.
        let w2 = world(&[("x", 1, 3), ("y", CAMP_NEWBIE, 3)]);
        let mut m2 = TeamManager::default();
        m2.invite("x", "y", &lookup(&w2)).unwrap();
        m2.reply("y", "x", true, &lookup(&w2)).unwrap();
    }

    #[test]
    fn kick_removes_member_and_restores_camp() {
        let w = world(&[("a", 1, 3), ("b", 2, 3), ("c", 3, 3)]);
        let mut m = TeamManager::default();
        let id = party_ab(&mut m, &w);
        m.invite("a", "c", &lookup(&w)).unwrap();
        m.reply("c", "a", true, &lookup(&w)).unwrap();
        assert_eq!(m.kick("b", "c", &lookup(&w)).unwrap_err().code, "team_not_leader");
        assert_eq!(m.kick("a", "a", &lookup(&w)).unwrap_err().code, "team_not_member");
        let fx = m.kick("a", "b", &lookup(&w)).unwrap();
        assert!(m.team_of("b").is_none());
        assert!(fx.contains(&Effect::RestoreCamp("b".into())));
        assert!(fx.contains(&Effect::NoTeam("b".into())));
        assert!(fx.contains(&Effect::Snapshot(id)));
        let msg = "msg [N b] bị trục xuất khỏi đội ngũ.";
        for who in ["a", "b", "c"] {
            assert_eq!(lines_to(&fx, who), vec![msg], "kick message for {who}");
        }
    }

    #[test]
    fn change_leader_swaps_and_moves_camps() {
        let w = world(&[("a", 1, 3), ("b", 2, 3), ("c", 3, 3)]);
        let mut m = TeamManager::default();
        let id = party_ab(&mut m, &w);
        m.invite("a", "c", &lookup(&w)).unwrap();
        m.reply("c", "a", true, &lookup(&w)).unwrap();
        assert_eq!(m.change_leader("b", "c", &lookup(&w)).unwrap_err().code, "team_not_leader");
        let fx = m.change_leader("a", "b", &lookup(&w)).unwrap();
        let t = m.team_by_id(id).unwrap();
        assert_eq!(t.leader, "b");
        // Original swaps the two slots: old leader takes the new leader's place.
        assert_eq!(t.members, vec!["a".to_string(), "c".to_string()]);
        assert!(fx.contains(&Effect::RestoreCamp("b".into())));
        assert!(fx.contains(&Effect::SetCamp("a".into(), 2)));
        assert!(fx.contains(&Effect::SetCamp("c".into(), 2)));
        assert!(fx.contains(&Effect::Snapshot(id)));
        // Old invites belong to the old leader and are gone.
        assert!(!m.team_by_id(id).unwrap().has_invite("c"));
    }

    #[test]
    fn change_leader_fails_on_low_cap_and_newbie_camp() {
        // b can lead only 1 member, the party has 2.
        let w = world(&[("a", 1, 3), ("b", 1, 1), ("c", CAMP_NEWBIE, 3)]);
        let mut m = TeamManager::default();
        party_ab(&mut m, &w);
        m.invite("a", "c", &lookup(&w)).unwrap();
        m.reply("c", "a", true, &lookup(&w)).unwrap();
        let e = m.change_leader("a", "b", &lookup(&w)).unwrap_err();
        assert_eq!(e.code, "team_cap_low");
        assert_eq!(e.text, "[N b] không đủ thống lĩnh để làm đội trưởng.");
        assert_eq!(m.change_leader("a", "c", &lookup(&w)).unwrap_err().code, "team_camp");
        assert_eq!(m.team_of("a").unwrap().leader, "a");
    }

    #[test]
    fn change_leader_accepts_cap_equal_to_member_count() {
        // b can lead 2 members and the party has exactly 2 (b, c): R4 fails only when cap < count.
        let w = world(&[("a", 1, 3), ("b", 1, 2), ("c", 1, 3)]);
        let mut m = TeamManager::default();
        let id = party_ab(&mut m, &w);
        m.invite("a", "c", &lookup(&w)).unwrap();
        m.reply("c", "a", true, &lookup(&w)).unwrap();
        m.change_leader("a", "b", &lookup(&w)).unwrap();
        assert_eq!(m.team_by_id(id).unwrap().leader, "b");
    }

    #[test]
    fn member_leave_keeps_party_and_leader_leave_dismisses() {
        let w = world(&[("a", 1, 3), ("b", 2, 3), ("c", 3, 3)]);
        let mut m = TeamManager::default();
        let id = party_ab(&mut m, &w);
        m.invite("a", "c", &lookup(&w)).unwrap();
        m.reply("c", "a", true, &lookup(&w)).unwrap();

        let fx = m.leave("c", &lookup(&w));
        assert!(m.team_of("c").is_none());
        assert_eq!(m.team_by_id(id).unwrap().people(), vec!["a".to_string(), "b".to_string()]);
        assert!(fx.contains(&Effect::RestoreCamp("c".into())));
        assert!(fx.contains(&Effect::NoTeam("c".into())));
        assert!(fx.contains(&Effect::Snapshot(id)));
        assert_eq!(lines_to(&fx, "a"), vec!["msg [N c] đã rời khỏi đội ngũ."]);

        let fx = m.leave("a", &lookup(&w));
        assert!(m.team_by_id(id).is_none());
        for who in ["a", "b"] {
            assert_eq!(lines_to(&fx, who), vec!["msg Đội ngũ đã giải tán."]);
            assert!(fx.contains(&Effect::RestoreCamp(who.into())));
            assert!(fx.contains(&Effect::NoTeam(who.into())));
        }
        // Leaving with no party does nothing.
        assert!(m.leave("a", &lookup(&w)).is_empty());
    }

    #[test]
    fn dismiss_is_leader_only_and_party_of_one_stays() {
        let w = world(&[("a", 1, 3), ("b", 1, 3)]);
        let mut m = TeamManager::default();
        let id = party_ab(&mut m, &w);
        assert_eq!(m.dismiss("b").unwrap_err().code, "team_not_leader");
        // b leaves: a party of one (leader only) stays, as in the original.
        m.leave("b", &lookup(&w));
        assert_eq!(m.team_by_id(id).unwrap().people().len(), 1);
        let fx = m.dismiss("a").unwrap();
        assert!(m.team_by_id(id).is_none());
        assert!(fx.contains(&Effect::NoTeam("a".into())));
    }

    #[test]
    fn invite_ring_keeps_last_seven() {
        let mut entries = vec![("a", 1, 7)];
        let names: Vec<String> = (0..9).map(|i| format!("t{i}")).collect();
        for n in &names {
            entries.push((n.as_str(), 1, 3));
        }
        let w = world(&entries);
        let mut m = TeamManager::default();
        for n in &names {
            m.invite("a", n, &lookup(&w)).unwrap();
        }
        // t0 and t1 were overwritten by t7 and t8.
        assert_eq!(m.reply("t0", "a", true, &lookup(&w)).unwrap_err().code, "team_no_invite");
        assert_eq!(m.reply("t1", "a", true, &lookup(&w)).unwrap_err().code, "team_no_invite");
        m.reply("t8", "a", true, &lookup(&w)).unwrap();
    }
}
