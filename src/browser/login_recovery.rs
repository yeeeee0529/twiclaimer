//! 登入恢復的全域計數：健康檢查回報 `login_missing`／`login_required` 時，
//! session 先以 storageState 檔的 cookies（含 `auth-token`）重新登入；
//! 連續重試達上限仍未恢復就通知使用者一次。
//!
//! 登入狀態屬於整個 browser context（所有頻道共用），所以計數是全域的：
//! 任一頻道的健康檢查成功即視為登入已恢復並歸零。

use std::sync::{Arc, Mutex};

use async_trait::async_trait;

/// 預設的重試上限：重新登入 10 次後仍失敗就通知使用者。
pub(crate) const DEFAULT_LOGIN_RECOVERY_MAX_ATTEMPTS: u64 = 10;

/// 重試用盡時的通知接縫（正式端轉送 Discord／Telegram）。
#[async_trait]
pub(crate) trait LoginRecoveryAlertObserver: Send + Sync {
    async fn on_login_recovery_exhausted(&self, attempts: u64);
}

/// 一次登入失敗的處置：本次是第幾次重新登入，以及是否該通知使用者。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LoginRecoveryAttempt {
    pub(crate) attempt: u64,
    pub(crate) alert: bool,
}

#[derive(Default)]
struct TrackerState {
    /// 自上次健康成功以來已做過的重新登入次數。
    attempts: u64,
    /// 本輪失效是否已通知過（恢復後重置）。
    alerted: bool,
}

pub(crate) struct LoginRecoveryTracker {
    max_attempts: u64,
    observer: Option<Arc<dyn LoginRecoveryAlertObserver>>,
    state: Mutex<TrackerState>,
}

impl LoginRecoveryTracker {
    pub(crate) fn new(
        max_attempts: u64,
        observer: Option<Arc<dyn LoginRecoveryAlertObserver>>,
    ) -> Self {
        Self {
            max_attempts: max_attempts.max(1),
            observer,
            state: Mutex::new(TrackerState::default()),
        }
    }

    pub(crate) fn observer(&self) -> Option<Arc<dyn LoginRecoveryAlertObserver>> {
        self.observer.clone()
    }

    /// 記錄一次登入失敗：已重試 `max_attempts` 次仍失敗時回報 `alert`（每輪一次）。
    /// 之後仍持續重新登入（使用者可能已更新 storageState 檔）。
    pub(crate) fn record_login_failure(&self) -> LoginRecoveryAttempt {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let alert = state.attempts >= self.max_attempts && !state.alerted;
        if alert {
            state.alerted = true;
        }
        state.attempts += 1;
        LoginRecoveryAttempt {
            attempt: state.attempts,
            alert,
        }
    }

    /// 記錄健康成功：歸零並回傳歸零前的重試次數（0 表示原本就正常）。
    pub(crate) fn record_healthy(&self) -> u64 {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        std::mem::take(&mut *state).attempts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alerts_once_after_max_attempts_and_resets_on_healthy() {
        let tracker = LoginRecoveryTracker::new(3, None);
        let attempts: Vec<_> = (0..5).map(|_| tracker.record_login_failure()).collect();
        assert_eq!(
            attempts.iter().map(|a| a.attempt).collect::<Vec<_>>(),
            vec![1, 2, 3, 4, 5]
        );
        // 第 4 次失敗時已重試 3 次：只通知這一次。
        assert_eq!(
            attempts.iter().map(|a| a.alert).collect::<Vec<_>>(),
            vec![false, false, false, true, false]
        );

        assert_eq!(tracker.record_healthy(), 5);
        assert_eq!(tracker.record_healthy(), 0);

        // 恢復後重新計數，下一輪失效會再通知一次。
        let next: Vec<_> = (0..4).map(|_| tracker.record_login_failure()).collect();
        assert_eq!(next[0].attempt, 1);
        assert!(next[3].alert);
    }
}
