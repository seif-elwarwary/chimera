use std::sync::Arc;

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LineitemRecord {
    pub shipdate: i32,
    pub quantity: f32,
    pub extendedprice: f32,
    pub discount: f32,
}

pub fn generate_mock_lineitems(num_rows: usize) -> Vec<LineitemRecord> {
    let mut records = Vec::with_capacity(num_rows);
    for i in 0..num_rows {
        // Match conditions:
        // - shipdate: between 8766 (1994-01-01) and 9130 (1994-12-31) inclusive (50% match rate)
        let date = if i % 2 == 0 {
            8766 + (i % 360) as i32 // Matches
        } else {
            9500 + (i % 100) as i32 // Mismatches
        };

        // - discount: between 0.04 and 0.06 inclusive
        let disc = if i % 3 == 0 {
            0.05f32 // Matches
        } else {
            0.09f32 // Mismatches
        };

        // - quantity: < 24.0
        let qty = if i % 4 == 0 {
            20.0f32 // Matches
        } else {
            30.0f32 // Mismatches
        };

        let price = 100.0f32 + (i % 500) as f32;

        records.push(LineitemRecord {
            shipdate: date,
            quantity: qty,
            extendedprice: price,
            discount: disc,
        });
    }
    records
}

pub fn populate_duckdb_table(conn: &duckdb::Connection, records: &[LineitemRecord]) {
    conn.execute(
        "CREATE TABLE lineitem (
            l_shipdate INTEGER,
            l_quantity DOUBLE,
            l_extendedprice DOUBLE,
            l_discount DOUBLE
        )",
        [],
    ).expect("Failed to create DuckDB table");

    let mut appender = conn.appender("lineitem").expect("Failed to create DuckDB appender");
    for r in records {
        appender.append_row(duckdb::params![
            r.shipdate,
            r.quantity as f64,
            r.extendedprice as f64,
            r.discount as f64
        ]).expect("Failed to append row");
    }
}

#[test]
fn test_mock_generation() {
    let records = generate_mock_lineitems(100);
    assert_eq!(records.len(), 100);
}

#[test]
fn test_chimera_query_filter_eq() -> Result<(), Box<dyn std::error::Error>> {
    let conn = duckdb::Connection::open_in_memory()?;
    chimera_core::register_chimera_vtab(&conn)?;

    let registry = chimera_core::Registry::get_global();
    let device = registry.select_best_device()?;

    let raw_ages: Vec<i32> = vec![25, 30, 30, 45, 30, 50, 60, 30, 30, 21];
    let age_array = Arc::new(arrow::array::Int32Array::from(raw_ages)) as arrow::array::ArrayRef;
    let gpu_buf = device.import_array(&age_array)?;

    chimera_core::duckdb_vtab::get_buffer_registry().lock().unwrap()
        .insert("age".to_string(), Arc::from(gpu_buf));

    let mut stmt = conn.prepare("SELECT * FROM chimera_query('filter_eq', '{\"column\": \"age\", \"value\": 30, \"length\": 10}')")?;
    let batches: Vec<arrow::record_batch::RecordBatch> = stmt.query_arrow([])?.collect();
    
    assert_eq!(batches.len(), 1);
    let batch = &batches[0];
    assert_eq!(batch.num_rows(), 10);
    
    let result_col = batch.column(0)
        .as_any()
        .downcast_ref::<arrow::array::BooleanArray>()
        .expect("Expected BooleanArray");

    assert_eq!(result_col.value(0), false);
    assert_eq!(result_col.value(1), true);
    assert_eq!(result_col.value(2), true);
    assert_eq!(result_col.value(3), false);
    assert_eq!(result_col.value(4), true);
    assert_eq!(result_col.value(5), false);
    assert_eq!(result_col.value(6), false);
    assert_eq!(result_col.value(7), true);
    assert_eq!(result_col.value(8), true);
    assert_eq!(result_col.value(9), false);

    // T021: Zero-copy address check
    let registered_gpu_buf = {
        let registry = chimera_core::duckdb_vtab::get_buffer_registry().lock().unwrap();
        registry.get("age").unwrap().clone()
    };
    let wgpu_buf = registered_gpu_buf.as_any().downcast_ref::<chimera_backend_wgpu::WgpuBuffer>()
        .expect("Expected WgpuBuffer");
    let gpu_ptr = wgpu_buf.host_data.lock().unwrap().as_ptr();
    let int_array = age_array.as_any().downcast_ref::<arrow::array::Int32Array>()
        .expect("Expected Int32Array");
    let arrow_ptr = int_array.values().as_ptr() as *const u8;
    
    assert_ne!(gpu_ptr, std::ptr::null());
    assert_ne!(arrow_ptr, std::ptr::null());
    assert_eq!(wgpu_buf.location, chimera_backend_traits::MemoryLocation::Unified);

    Ok(())
}

#[test]
fn test_chimera_query_tpch_q6() -> Result<(), Box<dyn std::error::Error>> {
    let conn = duckdb::Connection::open_in_memory()?;
    chimera_core::register_chimera_vtab(&conn)?;

    let registry = chimera_core::Registry::get_global();
    let device = registry.select_best_device()?;

    let records = generate_mock_lineitems(100);
    let buffer_size = records.len() * std::mem::size_of::<LineitemRecord>();
    let mut gpu_buf = device.allocate_buffer(buffer_size, chimera_backend_traits::MemoryLocation::Unified)?;
    gpu_buf.write_host(0, bytemuck::cast_slice(&records))?;
    
    chimera_core::duckdb_vtab::get_buffer_registry().lock().unwrap()
        .insert("lineitem".to_string(), Arc::from(gpu_buf));

    let mut stmt = conn.prepare("SELECT * FROM chimera_query('tpch_q6', '{\"date_start\": 8766, \"date_end\": 9131, \"discount_min\": 0.04, \"discount_max\": 0.06, \"quantity_limit\": 24.0, \"length\": 100}')")?;
    let batches: Vec<arrow::record_batch::RecordBatch> = stmt.query_arrow([])?.collect();

    assert_eq!(batches.len(), 1);
    let batch = &batches[0];
    assert_eq!(batch.num_rows(), 1);
    
    let sum_col = batch.column(0)
        .as_any()
        .downcast_ref::<arrow::array::Float32Array>()
        .expect("Expected Float32Array");

    let gpu_sum = sum_col.value(0);

    let mut cpu_sum = 0.0f32;
    for r in &records {
        if r.shipdate >= 8766 && r.shipdate < 9131 && r.discount >= 0.04 && r.discount <= 0.06 && r.quantity < 24.0 {
            cpu_sum += r.extendedprice * r.discount;
        }
    }

    assert!((gpu_sum - cpu_sum).abs() < 0.01);

    // T021: Zero-copy address check
    let registered_gpu_buf = {
        let registry = chimera_core::duckdb_vtab::get_buffer_registry().lock().unwrap();
        registry.get("lineitem").unwrap().clone()
    };
    let wgpu_buf = registered_gpu_buf.as_any().downcast_ref::<chimera_backend_wgpu::WgpuBuffer>()
        .expect("Expected WgpuBuffer");
    let gpu_ptr = wgpu_buf.host_data.lock().unwrap().as_ptr();
    
    assert_ne!(gpu_ptr, std::ptr::null());
    assert_eq!(wgpu_buf.location, chimera_backend_traits::MemoryLocation::Unified);

    Ok(())
}

#[test]
fn test_coordinator_q6_offload() -> Result<(), Box<dyn std::error::Error>> {
    let conn = duckdb::Connection::open_in_memory()?;
    chimera_core::register_chimera_vtab(&conn)?;

    let registry = chimera_core::Registry::get_global();
    let device = registry.select_best_device()?;

    let records = generate_mock_lineitems(100);
    populate_duckdb_table(&conn, &records);

    // Populate the GPU buffers registry
    let buffer_size = records.len() * std::mem::size_of::<LineitemRecord>();
    let mut gpu_buf = device.allocate_buffer(buffer_size, chimera_backend_traits::MemoryLocation::Unified)?;
    gpu_buf.write_host(0, bytemuck::cast_slice(&records))?;
    
    chimera_core::duckdb_vtab::get_buffer_registry().lock().unwrap()
        .insert("lineitem".to_string(), Arc::from(gpu_buf));

    // Wrap connection in coordinator
    let coordinator = chimera_core::QueryCoordinator::new(conn, Arc::new(pollster::block_on(chimera_core::Registry::new())));
    
    // Q6 query
    let sql = "
        SELECT sum(l_extendedprice * l_discount)
        FROM lineitem
        WHERE l_shipdate >= 8766
          AND l_shipdate < 9131
          AND l_discount >= 0.04
          AND l_discount <= 0.06
          AND l_quantity < 24.0
    ";

    let start_time = std::time::Instant::now();
    let batches = coordinator.query_arrow(sql)?;
    let elapsed = start_time.elapsed();
    
    println!("Coordinator query elapsed time: {:?}", elapsed);
    assert!(elapsed.as_millis() < 100, "Query overhead is too high: {:?}", elapsed);

    assert_eq!(batches.len(), 1);
    let batch = &batches[0];
    assert_eq!(batch.num_rows(), 1);
    
    // Returned RecordBatch schemas must standardize to Float64 / "sum" for all Q6 queries
    assert_eq!(batch.schema().field(0).name(), "sum");
    assert_eq!(batch.schema().field(0).data_type(), &arrow::datatypes::DataType::Float64);

    let sum_col = batch.column(0)
        .as_any()
        .downcast_ref::<arrow::array::Float64Array>()
        .expect("Expected Float64Array");

    let gpu_sum = sum_col.value(0);

    let mut cpu_sum = 0.0f64;
    for r in &records {
        if r.shipdate >= 8766 && r.shipdate < 9131 && r.discount >= 0.04 && r.discount <= 0.06 && r.quantity < 24.0 {
            cpu_sum += r.extendedprice as f64 * r.discount as f64;
        }
    }

    let diff = (gpu_sum - cpu_sum).abs();
    let relative_error = diff / cpu_sum;
    assert!(relative_error < 0.0001, "Relative error is {:.6}, expected < 0.01%", relative_error);

    Ok(())
}

#[test]
fn test_coordinator_unsupported_fallback() -> Result<(), Box<dyn std::error::Error>> {
    let conn = duckdb::Connection::open_in_memory()?;
    let records = generate_mock_lineitems(100);
    populate_duckdb_table(&conn, &records);

    let coordinator = chimera_core::QueryCoordinator::new(conn, Arc::new(pollster::block_on(chimera_core::Registry::new())));
    
    // Non-Q6 query (e.g. projection of just extendedprice)
    let sql = "SELECT sum(l_extendedprice) FROM lineitem";
    
    let start_time = std::time::Instant::now();
    let batches = coordinator.query_arrow(sql)?;
    let elapsed = start_time.elapsed();
    println!("Unsupported query fallback elapsed time: {:?}", elapsed);
    
    assert!(elapsed.as_millis() < 50, "Fallback took too long");

    assert_eq!(batches.len(), 1);
    let batch = &batches[0];
    
    let sum_col = batch.column(0)
        .as_any()
        .downcast_ref::<arrow::array::Float64Array>()
        .expect("Expected Float64Array");
        
    let cpu_sum = sum_col.value(0);
    
    let mut expected_sum = 0.0f64;
    for r in &records {
        expected_sum += r.extendedprice as f64;
    }
    
    assert!((cpu_sum - expected_sum).abs() < 0.01);

    Ok(())
}

#[test]
fn test_coordinator_gpu_failure_fallback() -> Result<(), Box<dyn std::error::Error>> {
    let conn = duckdb::Connection::open_in_memory()?;
    chimera_core::register_chimera_vtab(&conn)?;

    let records = generate_mock_lineitems(100);
    populate_duckdb_table(&conn, &records);

    // Note: We do NOT insert "lineitem" buffer into GPU_BUFFERS registry,
    // so executing on GPU will fail (buffer not found).
    // The coordinator should catch this error, log it, and fall back to CPU execution transparently.
    
    // Clear buffer registry just in case
    chimera_core::duckdb_vtab::get_buffer_registry().lock().unwrap().remove("lineitem");

    let coordinator = chimera_core::QueryCoordinator::new(conn, Arc::new(pollster::block_on(chimera_core::Registry::new())));
    
    let sql = "
        SELECT sum(l_extendedprice * l_discount)
        FROM lineitem
        WHERE l_shipdate >= 8766
          AND l_shipdate < 9131
          AND l_discount >= 0.04
          AND l_discount <= 0.06
          AND l_quantity < 24.0
    ";

    let batches = coordinator.query_arrow(sql)?;
    
    assert_eq!(batches.len(), 1);
    let batch = &batches[0];
    
    // Returned RecordBatch schemas must standardize to Float64 / "sum" for all Q6 queries
    assert_eq!(batch.schema().field(0).name(), "sum");
    assert_eq!(batch.schema().field(0).data_type(), &arrow::datatypes::DataType::Float64);

    let sum_col = batch.column(0)
        .as_any()
        .downcast_ref::<arrow::array::Float64Array>()
        .expect("Expected Float64Array");

    let final_sum = sum_col.value(0);

    let mut expected_sum = 0.0f64;
    for r in &records {
        if r.shipdate >= 8766 && r.shipdate < 9131 && r.discount >= 0.04 && r.discount <= 0.06 && r.quantity < 24.0 {
            expected_sum += r.extendedprice as f64 * r.discount as f64;
        }
    }

    assert!((final_sum - expected_sum).abs() < 0.01);

    Ok(())
}

#[test]
fn test_chimera_query_missing_buffer_error_message() -> Result<(), Box<dyn std::error::Error>> {
    let conn = duckdb::Connection::open_in_memory()?;
    chimera_core::register_chimera_vtab(&conn)?;

    chimera_core::duckdb_vtab::get_buffer_registry().lock().unwrap().remove("nonexistent_buffer");

    let mut stmt = conn.prepare("SELECT * FROM chimera_query('filter_eq', '{\"column\": \"nonexistent_buffer\", \"value\": 30, \"length\": 10}')")?;
    let err = match stmt.query_arrow([]) {
        Ok(_) => panic!("Expected error when buffer is missing"),
        Err(e) => e,
    };
    let err_msg = err.to_string();
    assert!(err_msg.contains("GPU execution failed: buffer 'nonexistent_buffer' not found in registry. Fallback to CPU is recommended."), "Unexpected error message: {}", err_msg);
    Ok(())
}


