//! Helper kecil lintas modul.

use std::sync::{Mutex, MutexGuard};

/// Kunci mutex tanpa panic bila mutex pernah poisoned oleh panic di thread lain.
///
/// State yang dilindungi di proyek ini berupa cache, antrean sesi, dan koneksi
/// SQLite; melanjutkan dengan isi terakhir lebih aman untuk server ACS daripada
/// menjatuhkan proses (release memakai `panic = "abort"`) hanya karena satu
/// request gagal di tengah jalan.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
