//! Muestra de GPU mediante el contador de rendimiento de Windows
//! (`\\GPU Engine(*)\Utilization Percentage`), el mismo que usa el Performance Monitor.
//!
//! En la versión 0.58 de la crate `windows` los handles de PDH son `isize`
//! (los tipos `PDH_HQUERY` / `PDH_HCOUNTER` no existen en esta versión).

use std::mem::size_of;
use windows::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_MORE_DATA,
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhOpenQueryW,
};
use windows::core::PCWSTR;
use windows::core::w;

/// Ruta en inglés del contador de uso de GPU (funciona en cualquier idioma de Windows).
const COUNTER_PATH: windows::core::PCWSTR = w!("\\GPU Engine(*)\\Utilization Percentage");

/// Monitor de GPU: expone el uso máximo (%) de todas las GPUs.
pub struct GpuMonitor {
    query: isize,
    counter: isize,
    /// Buffer reutilizable, alineado a u64 (PDH requiere esa alineación para el array).
    buffer: Vec<u64>,
}

impl GpuMonitor {
    pub fn new() -> Option<Self> {
        unsafe {
            // PdhOpenQueryW: los handles salen por puntero (`*mut isize`).
            let mut query: isize = 0;
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            // PdhAddEnglishCounterW: el counter también sale por puntero.
            let mut counter: isize = 0;
            if PdhAddEnglishCounterW(query, COUNTER_PATH, 0, &mut counter) != 0 {
                let _ = PdhCloseQuery(query);
                return None;
            }
            // Línea base para las tarifas (rate counters).
            if PdhCollectQueryData(query) != 0 {
                let _ = PdhCloseQuery(query);
                return None;
            }
            Some(Self {
                query,
                counter,
                buffer: Vec::new(),
            })
        }
    }

    /// Devuelve el uso máximo (%) entre todas las GPUs, o None si no hay datos.
    pub fn sample(&mut self) -> Option<f32> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            // Pedir el tamaño necesario del array (sin buffer).
            let mut bytes: u32 = 0;
            let mut count: u32 = 0;
            let status = PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                None,
            );
            if status != PDH_MORE_DATA || count == 0 || bytes == 0 {
                return None;
            }
            // Alinear el buffer a u64 y pedir el array.
            let words = (bytes as usize + size_of::<u64>() - 1) / size_of::<u64>();
            if self.buffer.len() < words {
                self.buffer.resize(words, 0);
            }
            let status = PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                Some(self.buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>()),
            );
            if status != 0 {
                return None;
            }
            // Leer los valores de todos los ítems.
            let items = std::slice::from_raw_parts(
                self.buffer.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
                count as usize,
            );
            let mut max = 0.0f64;
            for item in items {
                // Descartar entradas sin datos válidos (CStatus: 0 = válida, 1 = nueva).
                if item.FmtValue.CStatus != 0 && item.FmtValue.CStatus != 1 {
                    continue;
                }
                // La unión fue pedida como PDH_FMT_DOUBLE, así que el
                // payload doubleValue es válido.
                let v = item.FmtValue.Anonymous.doubleValue;
                if v > max {
                    max = v;
                }
            }
            if max > 0.0 {
                Some(max as f32)
            } else {
                None
            }
        }
    }
}

impl Drop for GpuMonitor {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}
