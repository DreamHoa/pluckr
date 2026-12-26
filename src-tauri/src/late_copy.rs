//! 模拟复制后没等到选中的内容（selection.rs 的 COPY_WAIT_MS）：前台程序可能只是慢，过一会儿才写进剪贴板，把用户原来的内容盖掉。
//! 所以超时后再盯一会儿，等它写进来就把原来的放回。这里只有判断，读系统状态、真的放回在 selection.rs。
//! 要分清是谁写的：
//! - 剪贴板的主人不是当时的前台程序：别的程序、本软件自己写的，不动。
//! - 主人是它，但这期间用户按过复制 / 剪切键，或在它的窗口上点过鼠标（右键菜单、复制按钮、划选即复制）：
//!   分不清是模拟的那次还是用户自己复制的，不动。宁可漏放回，不盖掉用户刚复制的。
//!   （看用户按没按过复制键，照 selection-hook 的 ClipboardActivityState；它用键盘钩子，这里只在盯的这一秒里查按键状态，平时不监听键盘）

/// 某一刻看到的情形
#[derive(Debug, Clone, Copy)]
pub struct Look {
    /// 剪贴板序号，每写一次变一次
    pub seq: u32,
    /// 写剪贴板的程序的进程号；0 = 不知道
    pub owner: u32,
    /// 上一次看到现在，用户可能自己复制过
    pub user_copied: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Next {
    /// 接着盯
    Wait,
    /// 晚到的内容写完了：放回原来的
    Restore,
    /// 剪贴板里是别人的东西，或分不清：不动，也不用再盯
    Leave,
}

/// 一次还没等到结果的模拟复制
#[derive(Debug, Clone)]
pub struct Watch {
    /// 开始盯时的剪贴板序号
    before: u32,
    /// 模拟复制发给了哪些程序，一次一条：没等到又唤起一次，同一个程序会有两条，它会晚到两次
    sent_to: Vec<u32>,
    user_copied: bool,
    /// 变了以后的序号，和它连着几次没再变
    landed: Option<(u32, u32)>,
}

/// 变了以后连着这么多次没再变才算写完（程序会分几次写入不同格式）
const SETTLED: u32 = 2;

// 有几个只有 selection.rs（Windows）用
#[cfg_attr(not(windows), allow(dead_code))]
impl Watch {
    pub fn new(before: u32, sent_to: Vec<u32>) -> Self {
        Watch { before, sent_to, user_copied: false, landed: None }
    }

    pub fn next(&mut self, look: Look) -> Next {
        self.user_copied |= look.user_copied;
        if look.seq == self.before {
            return Next::Wait;
        }
        if !self.is_late_copy(look) {
            return Next::Leave;
        }
        let quiet = match self.landed {
            Some((seq, n)) if seq == look.seq => n + 1,
            _ => 0,
        };
        self.landed = Some((look.seq, quiet));
        if quiet >= SETTLED { Next::Restore } else { Next::Wait }
    }

    /// 内容已经来了，在等它写完
    pub fn landed(&self) -> bool {
        self.landed.is_some()
    }

    /// 又要动剪贴板了（再次唤起、贴回）：手上存的那份还是不是用户原来的内容。
    /// 剪贴板没变过，或变成了晚到的内容（还没来得及放回）都是；用户后来又复制了别的就不是
    pub fn saved_still_good(&mut self, look: Look) -> bool {
        self.user_copied |= look.user_copied;
        look.seq == self.before || self.is_late_copy(look)
    }

    /// 开始盯到现在剪贴板变过没有
    pub fn changed(&self, look: Look) -> bool {
        look.seq != self.before
    }

    /// 可能还欠着写入的程序，欠几次就有几条
    pub fn sent_to(&self) -> &[u32] {
        &self.sent_to
    }

    /// owner 晚到了一次以后，还欠着的
    pub fn still_owed(&self, owner: u32) -> Vec<u32> {
        let mut left = self.sent_to.clone();
        if let Some(i) = left.iter().position(|p| *p == owner) {
            left.remove(i);
        }
        left
    }

    fn is_late_copy(&self, look: Look) -> bool {
        !self.user_copied && self.sent_to.contains(&look.owner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: u32 = 7;

    fn look(seq: u32, owner: u32) -> Look {
        Look { seq, owner, user_copied: false }
    }

    fn run(looks: &[Look]) -> Vec<Next> {
        let mut w = Watch::new(10, vec![APP]);
        looks.iter().map(|l| w.next(*l)).collect()
    }

    #[test]
    fn late_copy_is_restored_once_it_stops_changing() {
        use Next::*;
        // 没变时主人是谁都不要紧；变了以后又变一次，重新数
        assert_eq!(run(&[look(10, 3), look(10, 0), look(12, APP), look(13, APP), look(13, APP), look(13, APP)]), [Wait, Wait, Wait, Wait, Wait, Restore]);
        // 一直没来：一直等（到点由调用方停）
        assert_eq!(run(&[look(10, APP); 5]), [Wait; 5]);
    }

    #[test]
    fn copies_by_others_or_by_the_user_are_left_alone() {
        // 只差主人：别的程序写的、不知道谁写的
        assert_eq!(run(&[look(11, APP + 1)]), [Next::Leave]);
        assert_eq!(run(&[look(11, 0)]), [Next::Leave]);
        // 主人对，但之前（剪贴板还没变时）用户按过复制键
        let pressed = Look { user_copied: true, ..look(10, APP) };
        assert_eq!(run(&[pressed, look(11, APP)]), [Next::Wait, Next::Leave]);
        // 晚到的内容来了、还没写完，用户又复制了
        assert_eq!(run(&[look(11, APP), Look { user_copied: true, ..look(12, APP) }]), [Next::Wait, Next::Leave]);
        // 来了以后被别的程序换掉
        assert_eq!(run(&[look(11, APP), look(12, 3)]), [Next::Wait, Next::Leave]);
    }

    #[test]
    fn next_summon_keeps_the_oldest_saved_content() {
        let good = |l: Look| Watch::new(10, vec![APP]).saved_still_good(l);
        assert!(good(look(10, 3)), "没变过");
        assert!(good(Look { user_copied: true, ..look(10, 3) }), "按了键但什么也没复制到");
        assert!(good(look(11, APP)), "晚到的内容刚来，还没放回");
        // 对照：用户自己复制的、别的程序写的才是现在的「原来的内容」
        assert!(!good(Look { user_copied: true, ..look(11, APP) }));
        assert!(!good(look(11, 3)));
        // 前一次盯的时候看到过用户按复制键，这次照样算
        let mut w = Watch::new(10, vec![APP]);
        w.next(Look { user_copied: true, ..look(10, APP) });
        assert!(!w.saved_still_good(look(11, APP)));
    }

    #[test]
    fn each_simulated_copy_can_arrive_late_once() {
        // 同一个程序唤起过两次：晚到一次以后还欠一次；另一个程序的不受影响
        let w = Watch::new(10, vec![APP, 3, APP]);
        assert_eq!(w.still_owed(APP), [3, APP]);
        assert_eq!(w.still_owed(3), [APP, APP]);
        // 对照：只唤起过一次的，来过就不欠了
        assert!(Watch::new(10, vec![APP]).still_owed(APP).is_empty());
    }
}
