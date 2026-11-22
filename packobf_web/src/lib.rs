pub use wasm_bindgen_rayon::init_thread_pool;
extern crate console_error_panic_hook;
use packobf::options::Options;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

#[wasm_bindgen(start)]
pub fn init() {
    console_error_panic_hook::set_once();
}

use tokio::sync::{mpsc, oneshot, watch};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub async fn process_zip(
    input_bytes: Vec<u8>,
    options: JsValue,
    progress_cb: js_sys::Function,
    log_cb: js_sys::Function,
) -> Result<Vec<u8>, JsValue> {
    let options: Options = serde_wasm_bindgen::from_value(options)?;

    let (progress_tx, mut progress_rx) = watch::channel(packobf::Progress::Idle);

    let (log_tx, mut log_rx) = mpsc::unbounded_channel::<packobf::LogMessage>();

    let (result_tx, mut result_rx) = oneshot::channel::<Result<Vec<u8>, String>>();

    rayon::spawn(move || {
        let result = packobf::process_zip(input_bytes, &options, progress_tx, &log_tx, &None);

        let _ = result_tx.send(result.map_err(|e| e.to_string()));
    });

    let mut progress_open = true;
    let mut logs_open = true;

    loop {
        tokio::select! {
            result = &mut result_rx => {
                while let Ok(log) = log_rx.try_recv() {
                    let value =
                        serde_wasm_bindgen::to_value(&log)?;

                    log_cb.call1(&JsValue::NULL, &value)?;
                }

                let progress = progress_rx.borrow_and_update().clone();

                let value = serde_wasm_bindgen::to_value(&progress)?;

                progress_cb.call1(&JsValue::NULL, &value)?;

                let result = result.map_err(|_| {
                    JsValue::from_str(
                        "Processing thread terminated unexpectedly"
                    )
                })?;

                return result.map_err(
                    |e| JsValue::from_str(&e)
                );
            }

            changed = progress_rx.changed(), if progress_open => {
                match changed {
                    Ok(()) => {
                        let progress = progress_rx.borrow_and_update().clone();

                        let value = serde_wasm_bindgen::to_value(&progress)?;

                        progress_cb.call1(
                            &JsValue::NULL,
                            &value,
                        )?;
                    }
                    Err(_) => {
                        progress_open = false;
                    }
                }
            }

            log = log_rx.recv(), if logs_open => {
                match log {
                    Some(log) => {
                        let value =
                            serde_wasm_bindgen::to_value(&log)?;

                        log_cb.call1(
                            &JsValue::NULL,
                            &value,
                        )?;
                    }
                    None => {
                        logs_open = false;
                    }
                }
            }
        }
    }
}
