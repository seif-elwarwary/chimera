use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicUsize, Ordering};
use arrow::record_batch::RecordBatch;
use duckdb::vtab::{BindInfo, InitInfo, TableFunctionInfo, VTab, to_duckdb_logical_type, record_batch_to_duckdb_data_chunk};
use duckdb::core::{DataChunkHandle, LogicalTypeHandle, LogicalTypeId};
use duckdb::{Connection, Error};
use chimera_backend_traits::{GpuBuffer, GpuDevice};
use chimera_backend_wgpu::{WgpuDevice, WgpuBuffer};

// Global registry for GPU buffers mapping column/table names to buffer instances
pub static GPU_BUFFERS: OnceLock<Mutex<HashMap<String, Arc<dyn GpuBuffer>>>> = OnceLock::new();

pub fn get_buffer_registry() -> &'static Mutex<HashMap<String, Arc<dyn GpuBuffer>>> {
    GPU_BUFFERS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Represents the deserialized query parameters for execution routing.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
pub struct QueryParams {
    pub column: Option<String>,
    pub value: Option<serde_json::Value>,
    pub date_start: Option<i32>,
    pub date_end: Option<i32>,
    pub discount_min: Option<f32>,
    pub discount_max: Option<f32>,
    pub quantity_limit: Option<f32>,
    pub length: usize,
}

/// Holds metadata and parameters parsed from SQL query arguments during binding.
/// Passed from `VTab::bind` to `VTab::func` and is read-only.
pub struct ChimeraBindData {
    pub query_name: String,
    pub params: QueryParams,
    pub schema: arrow::datatypes::SchemaRef,
}

/// Tracks the progress and local state of a dynamic GPU query run.
pub struct ChimeraInitData {
    pub offset: AtomicUsize,
    pub device: Arc<dyn GpuDevice>,
    pub result_cache: Mutex<Option<RecordBatch>>,
}

pub struct ChimeraVTab;

impl VTab for ChimeraVTab {
    type InitData = ChimeraInitData;
    type BindData = ChimeraBindData;

    fn bind(bind: &BindInfo) -> Result<Self::BindData, Box<dyn std::error::Error>> {
        let param_count = bind.get_parameter_count();
        if param_count != 2 {
            return Err(format!("Bad param count: {}, expected 2", param_count).into());
        }

        let query_name = bind.get_parameter(0).to_string();
        let params_str = bind.get_parameter(1).to_string();
        let params: QueryParams = serde_json::from_str(&params_str)?;

        let schema = match query_name.as_str() {
            "tpch_q6" => {
                let fields = vec![arrow::datatypes::Field::new("sum", arrow::datatypes::DataType::Float32, true)];
                arrow::datatypes::Schema::new(fields)
            }
            "filter_eq" => {
                let fields = vec![arrow::datatypes::Field::new("filter_result", arrow::datatypes::DataType::Boolean, true)];
                arrow::datatypes::Schema::new(fields)
            }
            other => return Err(format!("Unknown query type: {}", other).into()),
        };

        let schema_ref = Arc::new(schema);
        for field in schema_ref.fields() {
            let logical_type = to_duckdb_logical_type(field.data_type())?;
            bind.add_result_column(field.name(), logical_type);
        }

        Ok(ChimeraBindData {
            query_name,
            params,
            schema: schema_ref,
        })
    }

    fn init(_init: &InitInfo) -> Result<Self::InitData, Box<dyn std::error::Error>> {
        let registry = crate::Registry::get_global();
        let device = registry.select_best_device()?;
        Ok(ChimeraInitData {
            offset: AtomicUsize::new(0),
            device: device.clone(),
            result_cache: Mutex::new(None),
        })
    }

    fn func(func: &TableFunctionInfo<Self>, output: &mut DataChunkHandle) -> Result<(), Box<dyn std::error::Error>> {
        let init_data = func.get_init_data();
        let bind_data = func.get_bind_data();

        let mut cache_guard = init_data.result_cache.lock().unwrap();
        let batch = if let Some(ref batch) = *cache_guard {
            batch.clone()
        } else {
            let buf_name = match bind_data.query_name.as_str() {
                "tpch_q6" => "lineitem",
                _ => bind_data.params.column.as_deref().unwrap_or("lineitem"),
            };

            let registry = get_buffer_registry();
            let buffers = registry.lock().unwrap();
            let gpu_buf = buffers.get(buf_name)
                .ok_or_else(|| format!("GPU execution failed: buffer '{}' not found in registry. Fallback to CPU is recommended.", buf_name))?;

            let map_chimera_err = |e: chimera_backend_traits::ChimeraError| -> Box<dyn std::error::Error> {
                match e {
                    chimera_backend_traits::ChimeraError::OutOfMemory(msg) => {
                        format!("GPU query execution failed due to out-of-memory constraint: {}. Fallback to CPU is recommended.", msg).into()
                    }
                    chimera_backend_traits::ChimeraError::AlignmentError => {
                        "GPU query execution failed: memory alignment error (buffer pointer not page-aligned for zero-copy unified memory access). Fallback to CPU is recommended.".into()
                    }
                    chimera_backend_traits::ChimeraError::InvalidArgument(msg) => {
                        format!("GPU query execution failed: invalid argument: {}. Fallback to CPU is recommended.", msg).into()
                    }
                    other => {
                        format!("GPU query execution failed: {}. Fallback to CPU is recommended.", other).into()
                    }
                }
            };

            let new_batch = match bind_data.query_name.as_str() {
                "tpch_q6" => {
                    let wgpu_device = init_data.device.as_any().downcast_ref::<WgpuDevice>()
                        .ok_or("GPU execution failed: Selected device is not a WebGPU device")?;
                    let lineitems_wgpu = gpu_buf.as_any().downcast_ref::<WgpuBuffer>()
                        .ok_or("GPU execution failed: Lineitems buffer is not a WebGPU buffer")?;

                    let val = wgpu_device.execute_tpch_q6(
                        lineitems_wgpu,
                        bind_data.params.date_start.unwrap_or(0),
                        bind_data.params.date_end.unwrap_or(0),
                        bind_data.params.discount_min.unwrap_or(0.0),
                        bind_data.params.discount_max.unwrap_or(0.0),
                        bind_data.params.quantity_limit.unwrap_or(0.0),
                        bind_data.params.length,
                    ).map_err(map_chimera_err)?;

                    let array = arrow::array::Float32Array::from(vec![val]);
                    RecordBatch::try_new(
                        bind_data.schema.clone(),
                        vec![Arc::new(array) as Arc<dyn arrow::array::Array>],
                    )?
                }
                "filter_eq" => {
                    let target_val = match &bind_data.params.value {
                        Some(serde_json::Value::Number(num)) => num.as_i64().unwrap_or(0) as i32,
                        _ => 0,
                    };

                    let result_buf = init_data.device.execute_filter_eq_i32(
                        gpu_buf.as_ref(),
                        target_val,
                        bind_data.params.length,
                    ).map_err(map_chimera_err)?;

                    let arrow_buf = init_data.device.export_buffer(result_buf.as_ref()).map_err(map_chimera_err)?;
                    let boolean_buffer = arrow::buffer::BooleanBuffer::new(arrow_buf, 0, bind_data.params.length);
                    let array = arrow::array::BooleanArray::new(boolean_buffer, None);
                    RecordBatch::try_new(
                        bind_data.schema.clone(),
                        vec![Arc::new(array) as Arc<dyn arrow::array::Array>],
                    )?
                }
                other => return Err(format!("Unsupported query name: {}", other).into()),
            };
            *cache_guard = Some(new_batch.clone());
            new_batch
        };
        drop(cache_guard);

        let total_rows = batch.num_rows();
        let current_offset = init_data.offset.load(Ordering::Relaxed);

        if current_offset >= total_rows {
            output.set_len(0);
            return Ok(());
        }

        let chunk_size = 2048.min(total_rows - current_offset);
        let sliced_batch = batch.slice(current_offset, chunk_size);

        record_batch_to_duckdb_data_chunk(&sliced_batch, output)?;
        init_data.offset.store(current_offset + chunk_size, Ordering::Relaxed);

        Ok(())
    }

    fn parameters() -> Option<Vec<LogicalTypeHandle>> {
        Some(vec![
            LogicalTypeHandle::from(LogicalTypeId::Varchar),
            LogicalTypeHandle::from(LogicalTypeId::Varchar),
        ])
    }
}

pub fn register_chimera_vtab(conn: &Connection) -> Result<(), Error> {
    conn.register_table_function::<ChimeraVTab>("chimera_query")?;
    Ok(())
}
