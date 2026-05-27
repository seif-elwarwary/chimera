use std::sync::Arc;
use std::time::Instant;
use arrow::array::{ArrayRef, Date32Array, Float64Array};
use chimera_backend_traits::GpuDevice;
use chimera_core::Registry;
use chimera_backend_wgpu::WgpuDevice;

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LineitemRecord {
    pub shipdate: i32,
    pub quantity: f32,
    pub extendedprice: f32,
    pub discount: f32,
}

fn calculate_stats(durations: &[f64]) -> (f64, f64) {
    let count = durations.len() as f64;
    if count == 0.0 {
        return (0.0, 0.0);
    }
    let mean = durations.iter().sum::<f64>() / count;
    let variance = durations.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / count;
    let std_dev = variance.sqrt();
    (mean, std_dev)
}

fn print_engine_stats(name: &str, durations: &[f64], sum: f64) {
    let cold = durations[0];
    let warm_runs = &durations[1..];
    let (mean, std) = calculate_stats(warm_runs);
    println!("| {:<18} | {:>10.2} ms | {:>10.2} ms | {:>10.2} ms | Result Sum: {:<15.4} |", name, cold, mean, std, sum);
}

fn main() {
    // 1. Initialize Registry and get WebGPU device
    println!("Initializing WebGPU registry...");
    let registry = pollster::block_on(Registry::new());
    let device_dyn = registry.select_best_device().expect("Failed to select best device");
    println!("Selected GPU Device: {}", device_dyn.name());

    let device = device_dyn
        .as_any()
        .downcast_ref::<WgpuDevice>()
        .expect("Expected WgpuDevice");

    // 2. Generate TPC-H SF10 Lineitem mock data (60,012,150 rows)
    let num_rows = 60_012_150;
    println!("Generating mock TPC-H SF1 lineitem table ({} rows)...", num_rows);

    let mut shipdate_vals = Vec::with_capacity(num_rows);
    let mut quantity_vals = Vec::with_capacity(num_rows);
    let mut extendedprice_vals = Vec::with_capacity(num_rows);
    let mut discount_vals = Vec::with_capacity(num_rows);

    // Deterministic random generation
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
            0.05f64 // Matches
        } else {
            0.09f64 // Mismatches
        };

        // - quantity: < 24.0
        let qty = if i % 4 == 0 {
            20.0f64 // Matches
        } else {
            30.0f64 // Mismatches
        };

        let price = 100.0f64 + (i % 500) as f64;

        shipdate_vals.push(date);
        quantity_vals.push(qty);
        extendedprice_vals.push(price);
        discount_vals.push(disc);
    }

    let shipdate_arr = Arc::new(Date32Array::from(shipdate_vals.clone())) as ArrayRef;
    let quantity_arr = Arc::new(Float64Array::from(quantity_vals.clone())) as ArrayRef;
    let extendedprice_arr = Arc::new(Float64Array::from(extendedprice_vals.clone())) as ArrayRef;
    let discount_arr = Arc::new(Float64Array::from(discount_vals.clone())) as ArrayRef;

    // 3. Initialize DuckDB and load the dataset
    println!("Initializing in-memory DuckDB connection...");
    let conn = duckdb::Connection::open_in_memory().expect("Failed to open DuckDB connection");
    conn.execute(
        "CREATE TABLE lineitem (
            l_shipdate INTEGER,
            l_quantity DOUBLE,
            l_extendedprice DOUBLE,
            l_discount DOUBLE
        )",
        [],
    ).expect("Failed to create DuckDB table");

    println!("Bulk appending 6M rows to DuckDB table...");
    let ingestion_start = Instant::now();
    {
        let mut appender = conn.appender("lineitem").expect("Failed to create DuckDB appender");
        for i in 0..num_rows {
            appender.append_row(duckdb::params![
                shipdate_vals[i],
                quantity_vals[i],
                extendedprice_vals[i],
                discount_vals[i]
            ]).expect("Failed to append row");
        }
    }
    let ingestion_duration = ingestion_start.elapsed();
    println!("DuckDB Ingestion complete. Duration: {:?}", ingestion_duration);

    // Prepare DuckDB statement
    let mut duckdb_stmt = conn.prepare(
        "SELECT sum(l_extendedprice * l_discount)
         FROM lineitem
         WHERE l_shipdate >= ?
           AND l_shipdate < ?
           AND l_discount >= ?
           AND l_discount <= ?
           AND l_quantity < ?"
    ).expect("Failed to prepare DuckDB query");

    // 4. Run CPU Reference Benchmark (5 iterations)
    println!("Running CPU Reference Benchmark (5 iterations)...");
    let mut cpu_durations = Vec::new();
    let mut cpu_sum = 0.0f64;
    for _ in 0..5 {
        let start = Instant::now();
        let mut sum = 0.0f64;
        for i in 0..num_rows {
            let date = shipdate_arr.as_any().downcast_ref::<Date32Array>().unwrap().value(i);
            let qty = quantity_arr.as_any().downcast_ref::<Float64Array>().unwrap().value(i);
            let price = extendedprice_arr.as_any().downcast_ref::<Float64Array>().unwrap().value(i);
            let disc = discount_arr.as_any().downcast_ref::<Float64Array>().unwrap().value(i);

            let match_date = date >= 8766 && date < 9131;
            let match_disc = disc >= 0.04 && disc <= 0.06;
            let match_qty = qty < 24.0;

            if match_date && match_disc && match_qty {
                sum += price * disc;
            }
        }
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        cpu_sum = sum;
        cpu_durations.push(elapsed);
    }

    // 5. Run DuckDB Benchmark (5 iterations)
    println!("Running DuckDB Benchmark (5 iterations)...");
    let mut duckdb_durations = Vec::new();
    let mut duckdb_sum = 0.0f64;
    for _ in 0..5 {
        let start = Instant::now();
        let res: f64 = duckdb_stmt.query_row(duckdb::params![
            8766,      // 1994-01-01
            9131,      // 1995-01-01
            0.04,      // 0.05 - 0.01
            0.06,      // 0.05 + 0.01
            24.0,
        ], |row| row.get(0)).expect("Failed to query DuckDB");
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        duckdb_sum = res;
        duckdb_durations.push(elapsed);
    }

    // 6. Run Chimera GPU Benchmark (5 iterations)
    println!("Interleaving and uploading table to GPU...");
    let gpu_upload_start = Instant::now();
    let mut records = Vec::with_capacity(num_rows);
    for i in 0..num_rows {
        records.push(LineitemRecord {
            shipdate: shipdate_vals[i],
            quantity: quantity_vals[i] as f32,
            extendedprice: extendedprice_vals[i] as f32,
            discount: discount_vals[i] as f32,
        });
    }

    let buffer_size = num_rows * std::mem::size_of::<LineitemRecord>();
    let mut lineitems_gpu = device.allocate_buffer(buffer_size, chimera_backend_traits::MemoryLocation::Unified)
        .expect("Failed to allocate lineitems GPU buffer");
        
    lineitems_gpu.write_host(0, bytemuck::cast_slice(&records))
        .expect("Failed to write to lineitems GPU buffer");
        
    let upload_duration = gpu_upload_start.elapsed();
    println!("Upload complete. Duration: {:?}", upload_duration);

    let lineitems_wgpu = lineitems_gpu.as_any().downcast_ref::<chimera_backend_wgpu::WgpuBuffer>().unwrap();

    println!("Running Chimera GPU Benchmark (5 iterations)...");
    let mut gpu_durations = Vec::new();
    let mut gpu_sum = 0.0f32;
    for _ in 0..5 {
        let start = Instant::now();
        let res = device.execute_tpch_q6(
            lineitems_wgpu,
            8766,      // 1994-01-01
            9131,      // 1995-01-01
            0.04,      // 0.05 - 0.01
            0.06,      // 0.05 + 0.01
            24.0,
            num_rows,
        ).expect("Failed to execute GPU Q6");
        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
        gpu_sum = res;
        gpu_durations.push(elapsed);
    }

    // 7. Print Comparative Metrics Table
    println!("\n==========================================================================================");
    println!("|                     TPC-H SF1 Q6 BENCHMARK STATISTICS COMPARISON                       |");
    println!("==========================================================================================");
    println!("| Engine             |  Cold Run   |  Warm Avg   |  Warm Std   | Data Integrity Check        |");
    println!("------------------------------------------------------------------------------------------");
    print_engine_stats("CPU Reference", &cpu_durations, cpu_sum);
    print_engine_stats("DuckDB (In-Memory)", &duckdb_durations, duckdb_sum);
    print_engine_stats("Chimera GPU (WGPU)", &gpu_durations, gpu_sum as f64);
    println!("==========================================================================================");

    // Cross-verify query result correctness
    let diff_gpu_cpu = (gpu_sum as f64 - cpu_sum).abs();
    let diff_duck_cpu = (duckdb_sum - cpu_sum).abs();
    
    // Use relative error check for GPU due to f32 accumulation drift over millions of records
    let relative_gpu_diff = diff_gpu_cpu / cpu_sum;
    assert!(relative_gpu_diff < 0.0001, "GPU result differs significantly from CPU baseline (relative diff: {:.6})!", relative_gpu_diff);
    assert!(diff_duck_cpu < 1e-5, "DuckDB result differs from CPU baseline!");
    
    // Save pipeline cache to disk
    device.save_pipeline_cache().expect("Failed to save pipeline cache");
    
    println!("SUCCESS! All benchmark runs match baseline outputs.");
}
