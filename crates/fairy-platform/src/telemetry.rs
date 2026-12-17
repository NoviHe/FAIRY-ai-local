//! Read-only Windows host telemetry. Call `system_status` on a background worker:
//! CPU sampling deliberately waits 200 ms to calculate a real utilization delta.

use std::{fmt, path::Path};

pub fn animations_enabled() -> bool {
    #[cfg(windows)]
    {
        use windows::{
            Win32::UI::WindowsAndMessaging::{
                SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
                SystemParametersInfoW,
            },
            core::BOOL,
        };
        let mut enabled = BOOL::default();
        // This SPI query only reads the user's Windows animation preference.
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut enabled).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok()
            && enabled.as_bool()
    }
    #[cfg(not(windows))]
    false
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SystemStatus {
    pub cpu_percent: Option<f32>,
    pub memory_total_bytes: Option<u64>,
    pub memory_available_bytes: Option<u64>,
    pub disk_total_bytes: Option<u64>,
    pub disk_available_bytes: Option<u64>,
    pub uptime_seconds: Option<u64>,
    pub gpu_memory_total_bytes: Option<u64>,
    pub gpu_memory_used_bytes: Option<u64>,
    pub gpu_temperature_c: Option<u32>,
}

impl fmt::Display for SystemStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn value<T: fmt::Display>(value: Option<T>, suffix: &str) -> String {
            value
                .map(|v| format!("{v}{suffix}"))
                .unwrap_or_else(|| "tidak tersedia".into())
        }
        fn gib(value: Option<u64>) -> String {
            value
                .map(|v| format!("{:.2} GiB", v as f64 / 1_073_741_824.0))
                .unwrap_or_else(|| "tidak tersedia".into())
        }
        writeln!(
            f,
            "CPU: {}",
            value(self.cpu_percent.map(|v| format!("{v:.1}%")), "")
        )?;
        writeln!(
            f,
            "RAM: {} total, {} tersedia",
            gib(self.memory_total_bytes),
            gib(self.memory_available_bytes)
        )?;
        writeln!(
            f,
            "Disk proyek: {} total, {} tersedia",
            gib(self.disk_total_bytes),
            gib(self.disk_available_bytes)
        )?;
        writeln!(
            f,
            "Uptime: {}",
            value(self.uptime_seconds.map(|v| format!("{v} detik")), "")
        )?;
        write!(
            f,
            "GPU: {} total, {} terpakai, suhu {}",
            gib(self.gpu_memory_total_bytes),
            gib(self.gpu_memory_used_bytes),
            value(self.gpu_temperature_c.map(|v| format!("{v} °C")), "")
        )
    }
}

#[cfg(windows)]
pub fn system_status(root: &Path) -> SystemStatus {
    SystemStatus {
        cpu_percent: cpu_percent(),
        ..memory_disk_uptime_gpu(root)
    }
}

#[cfg(not(windows))]
pub fn system_status(_root: &Path) -> SystemStatus {
    SystemStatus::default()
}

#[cfg(windows)]
fn memory_disk_uptime_gpu(root: &Path) -> SystemStatus {
    use windows_sys::Win32::{
        Storage::FileSystem::GetDiskFreeSpaceExW,
        System::SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX},
    };

    let (memory_total_bytes, memory_available_bytes) = unsafe {
        let mut memory = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if GlobalMemoryStatusEx(&mut memory) != 0 {
            (Some(memory.ullTotalPhys), Some(memory.ullAvailPhys))
        } else {
            (None, None)
        }
    };

    let path: Vec<u16> = root
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let (disk_total_bytes, disk_available_bytes) = unsafe {
        let (mut available, mut total, mut free) = (0_u64, 0_u64, 0_u64);
        if GetDiskFreeSpaceExW(path.as_ptr(), &mut available, &mut total, &mut free) != 0 {
            (Some(total), Some(available))
        } else {
            (None, None)
        }
    };

    let (gpu_memory_total_bytes, gpu_memory_used_bytes, gpu_temperature_c) = nvml_status();
    SystemStatus {
        memory_total_bytes,
        memory_available_bytes,
        disk_total_bytes,
        disk_available_bytes,
        uptime_seconds: Some(unsafe { GetTickCount64() } / 1_000),
        gpu_memory_total_bytes,
        gpu_memory_used_bytes,
        gpu_temperature_c,
        ..SystemStatus::default()
    }
}

#[cfg(windows)]
fn cpu_percent() -> Option<f32> {
    use std::time::Duration;
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
    fn sample() -> Option<(u64, u64)> {
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        (unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0).then(|| {
            let ticks =
                |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
            (ticks(idle), ticks(kernel).saturating_add(ticks(user)))
        })
    }
    let before = sample()?;
    std::thread::sleep(Duration::from_millis(200));
    let after = sample()?;
    let total = after.1.checked_sub(before.1)?;
    let idle = after.0.checked_sub(before.0)?;
    (total > 0)
        .then(|| (100.0 * total.saturating_sub(idle) as f32 / total as f32).clamp(0.0, 100.0))
}

/// Uses only the fixed System32 NVML library path. Every unavailable API/sensor is `None`.
#[cfg(windows)]
fn nvml_status() -> (Option<u64>, Option<u64>, Option<u32>) {
    use std::ffi::c_void;
    use windows_sys::Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    };
    #[repr(C)]
    #[derive(Default)]
    struct NvmlMemory {
        total: u64,
        free: u64,
        used: u64,
    }
    type Init = unsafe extern "C" fn() -> i32;
    type Shutdown = unsafe extern "C" fn() -> i32;
    type Device = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
    type Memory = unsafe extern "C" fn(*mut c_void, *mut NvmlMemory) -> i32;
    type Temperature = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
    unsafe fn symbol<T: Copy>(module: HMODULE, name: &'static [u8]) -> Option<T> {
        let ptr = unsafe { GetProcAddress(module, name.as_ptr()) };
        // NVML publishes C ABI functions; transmute only after checking the returned address.
        ptr.map(|function| unsafe {
            std::mem::transmute_copy::<unsafe extern "system" fn() -> isize, T>(&function)
        })
    }
    // `LOAD_LIBRARY_SEARCH_SYSTEM32` pins resolution to System32 without trusting PATH.
    let path: Vec<u16> = "nvml.dll".encode_utf16().chain(Some(0)).collect();
    let module = unsafe {
        LoadLibraryExW(
            path.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        return (None, None, None);
    }
    unsafe {
        let (Some(init), Some(shutdown), Some(device_fn), Some(memory_fn), Some(temp_fn)) = (
            symbol::<Init>(module, b"nvmlInit_v2\0"),
            symbol::<Shutdown>(module, b"nvmlShutdown\0"),
            symbol::<Device>(module, b"nvmlDeviceGetHandleByIndex_v2\0"),
            symbol::<Memory>(module, b"nvmlDeviceGetMemoryInfo\0"),
            symbol::<Temperature>(module, b"nvmlDeviceGetTemperature\0"),
        ) else {
            FreeLibrary(module);
            return (None, None, None);
        };
        if init() != 0 {
            FreeLibrary(module);
            return (None, None, None);
        }
        let mut handle = std::ptr::null_mut();
        let output = if device_fn(0, &mut handle) == 0 {
            let mut memory = NvmlMemory::default();
            let memory_values = if memory_fn(handle, &mut memory) == 0 {
                (Some(memory.total), Some(memory.used))
            } else {
                (None, None)
            };
            let mut temperature = 0;
            let temp = (temp_fn(handle, 0, &mut temperature) == 0).then_some(temperature);
            (memory_values.0, memory_values.1, temp)
        } else {
            (None, None, None)
        };
        shutdown();
        FreeLibrary(module);
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_sensors_are_rendered_as_unavailable() {
        let status = SystemStatus::default();
        let rendered = status.to_string();
        assert!(rendered.contains("CPU: tidak tersedia"));
        assert!(rendered.contains("Disk proyek: tidak tersedia"));
        assert!(rendered.contains("GPU: tidak tersedia"));
    }

    #[test]
    fn display_formats_known_values() {
        let status = SystemStatus {
            cpu_percent: Some(12.34),
            uptime_seconds: Some(60),
            ..Default::default()
        };
        let rendered = status.to_string();
        assert!(rendered.contains("CPU: 12.3%"));
        assert!(rendered.contains("Uptime: 60 detik"));
    }
}
