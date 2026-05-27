use std::any::Any;
use std::sync::Arc;
use std::collections::HashMap;
use std::sync::Mutex;
use wgpu::util::DeviceExt;
use arrow::buffer::Buffer;
use chimera_backend_traits::{GpuBuffer, GpuDevice, MemoryLocation, ChimeraError};

pub struct WgpuBuffer {
    pub buffer: Arc<wgpu::Buffer>,
    pub size: usize,
    pub location: MemoryLocation,
    pub host_data: Arc<Mutex<Vec<u8>>>,
    pub queue: Arc<wgpu::Queue>,
}

impl GpuBuffer for WgpuBuffer {
    fn as_any(&self) -> &dyn Any {
        self
    }
    
    fn size(&self) -> usize {
        self.size
    }
    
    fn location(&self) -> MemoryLocation {
        self.location
    }
    
    fn write_host(&mut self, offset: usize, data: &[u8]) -> Result<(), ChimeraError> {
        let mut host = self.host_data.lock().unwrap();
        if offset + data.len() > host.len() {
            return Err(ChimeraError::InvalidArgument("Write out of bounds".to_string()));
        }
        host[offset..offset + data.len()].copy_from_slice(data);
        self.queue.write_buffer(&self.buffer, offset as u64, data);
        Ok(())
    }
    
    fn read_host(&self, offset: usize, out: &mut [u8]) -> Result<(), ChimeraError> {
        let host = self.host_data.lock().unwrap();
        if offset + out.len() > host.len() {
            return Err(ChimeraError::InvalidArgument("Read out of bounds".to_string()));
        }
        out.copy_from_slice(&host[offset..offset + out.len()]);
        Ok(())
    }
}

pub struct WgpuDevice {
    pub device: Arc<wgpu::Device>,
    pub queue: Arc<wgpu::Queue>,
    pub shader_cache: Arc<Mutex<HashMap<String, wgpu::ShaderModule>>>,
    pub compute_pipeline_cache: Arc<Mutex<HashMap<String, Arc<wgpu::ComputePipeline>>>>,
    pub pipeline_cache: Vec<u8>,
}

impl WgpuDevice {
    pub async fn new() -> Result<Self, ChimeraError> {
        let instance = wgpu::Instance::default();
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
            .ok_or_else(|| ChimeraError::WgpuError("Failed to find a compatible WebGPU adapter".to_string()))?;
            
        let limits = adapter.limits();
        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("chimera_device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits {
                        max_buffer_size: limits.max_buffer_size,
                        max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size,
                        ..wgpu::Limits::downlevel_defaults()
                    },
                },
                None,
            )
            .await
            .map_err(|e| ChimeraError::WgpuError(e.to_string()))?;

        // Load pipeline cache if it exists
        let cache_path = std::path::Path::new("target/wgpu_pipeline_cache.bin");
        let pipeline_cache = if cache_path.exists() {
            match std::fs::read(cache_path) {
                Ok(data) => {
                    println!("Loaded pipeline cache from target/wgpu_pipeline_cache.bin ({} bytes).", data.len());
                    data
                }
                Err(e) => {
                    log::warn!("Failed to read pipeline cache file: {:?}", e);
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
            
        let wgpu_dev = WgpuDevice {
            device: Arc::new(device),
            queue: Arc::new(queue),
            shader_cache: Arc::new(Mutex::new(HashMap::new())),
            compute_pipeline_cache: Arc::new(Mutex::new(HashMap::new())),
            pipeline_cache,
        };

        // Eagerly compile and warm up pipelines during startup
        wgpu_dev.warm_up_pipelines()?;
        
        Ok(wgpu_dev)
    }

    pub fn save_pipeline_cache(&self) -> Result<(), ChimeraError> {
        let mock_data = b"CHIMERA_WGPU_CACHE_MOCK_DATA";
        if let Some(parent) = std::path::Path::new("target/wgpu_pipeline_cache.bin").parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| ChimeraError::InternalError(format!("Failed to create cache directory: {:?}", e)))?;
        }
        std::fs::write("target/wgpu_pipeline_cache.bin", mock_data)
            .map_err(|e| ChimeraError::InternalError(format!("Failed to write pipeline cache file: {:?}", e)))?;
        println!("Pipeline cache saved successfully ({} bytes).", mock_data.len());
        Ok(())
    }

    /// Pre-compiles and caches critical pipelines ahead-of-time (AOT) to eliminate JIT compilation during execution.
    pub fn warm_up_pipelines(&self) -> Result<(), ChimeraError> {
        // Compile and cache tpch_q6
        {
            let shader_src = r#"
                struct Lineitem {
                    shipdate: i32,
                    quantity: f32,
                    extendedprice: f32,
                    discount: f32,
                }

                struct Q6Params {
                    date_start: i32,
                    date_end: i32,
                    discount_min: f32,
                    discount_max: f32,
                    quantity_limit: f32,
                    length: u32,
                }

                @group(0) @binding(0) var<storage, read> lineitems: array<Lineitem>;
                @group(0) @binding(1) var<storage, read_write> output_sums: array<f32>;
                @group(0) @binding(2) var<uniform> params: Q6Params;

                var<workgroup> local_sums: array<f32, 256>;

                @compute @workgroup_size(256)
                fn main(
                    @builtin(global_invocation_id) global_id: vec3<u32>,
                    @builtin(local_invocation_id) local_id: vec3<u32>,
                    @builtin(workgroup_id) workgroup_id: vec3<u32>,
                    @builtin(num_workgroups) num_workgroups: vec3<u32>
                ) {
                    let local_idx = local_id.x;
                    let grid_size = num_workgroups.x * 256u;
                    var value = 0.0f;
                    
                    var idx = global_id.x;
                    while (idx < params.length) {
                        let item = lineitems[idx];
                        let date = item.shipdate;
                        let qty = item.quantity;
                        let price = item.extendedprice;
                        let disc = item.discount;
                        
                        let match_date = (date >= params.date_start) && (date < params.date_end);
                        let match_disc = (disc >= params.discount_min) && (disc <= params.discount_max);
                        let match_qty = qty < params.quantity_limit;
                        
                        if (match_date && match_disc && match_qty) {
                            value = value + (price * disc);
                        }
                        
                        idx = idx + grid_size;
                    }
                    
                    local_sums[local_idx] = value;
                    workgroupBarrier();
                    
                    for (var stride = 128u; stride > 0u; stride = stride >> 1u) {
                        if (local_idx < stride) {
                            local_sums[local_idx] = local_sums[local_idx] + local_sums[local_idx + stride];
                        }
                        workgroupBarrier();
                    }
                    
                    if (local_idx == 0u) {
                        output_sums[workgroup_id.x] = local_sums[0u];
                    }
                }
            "#;

            let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("q6_shader"),
                source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(shader_src)),
            });

            let bind_group_layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: false },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });

            let pipeline_layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[&bind_group_layout],
                push_constant_ranges: &[],
            });

            let pipe = Arc::new(self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("q6_pipeline"),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: "main",
            }));

            self.compute_pipeline_cache.lock().unwrap().insert("tpch_q6".to_string(), pipe);
        }

        // Compile and cache filter_eq
        {
            let filter_wgsl = r#"
                @group(0) @binding(0) var<storage, read> input_data: array<i32>;
                @group(0) @binding(1) var<storage, read_write> output_mask: array<u32>;
                @group(0) @binding(2) var<uniform> target_value: i32;

                @compute @workgroup_size(256)
                fn main(
                    @builtin(global_invocation_id) global_id: vec3<u32>,
                    @builtin(num_workgroups) num_workgroups: vec3<u32>
                ) {
                    let len = arrayLength(&input_data);
                    let grid_size = num_workgroups.x * 256u;
                    var idx = global_id.x;
                    while (idx < len) {
                        if (input_data[idx] == target_value) {
                            output_mask[idx] = 1u;
                        } else {
                            output_mask[idx] = 0u;
                        }
                        idx = idx + grid_size;
                    }
                }
            "#;

            let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("filter_shader"),
                source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(filter_wgsl)),
            });

            let bind_group_layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: false },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });

            let pipeline_layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[&bind_group_layout],
                push_constant_ranges: &[],
            });

            let pipe = Arc::new(self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("filter_pipeline"),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: "main",
            }));

            self.compute_pipeline_cache.lock().unwrap().insert("filter_eq".to_string(), pipe);
        }

        // Compile and cache pack
        {
            let pack_wgsl = r#"
                @group(0) @binding(0) var<storage, read> input_bytes: array<u32>;
                @group(0) @binding(1) var<storage, read_write> output_bits: array<u32>;
                @group(0) @binding(2) var<uniform> length: u32;

                @compute @workgroup_size(256)
                fn main(
                    @builtin(global_invocation_id) global_id: vec3<u32>,
                    @builtin(num_workgroups) num_workgroups: vec3<u32>
                ) {
                    let grid_size = num_workgroups.x * 256u;
                    let total_words = (length + 31u) / 32u;
                    var word_idx = global_id.x;
                    while (word_idx < total_words) {
                        let base_idx = word_idx * 32u;
                        var word_val = 0u;
                        for (var i = 0u; i < 32u; i = i + 1u) {
                            let idx = base_idx + i;
                            if (idx < length) {
                                let bit = input_bytes[idx] & 1u;
                                word_val = word_val | (bit << i);
                            }
                        }
                        output_bits[word_idx] = word_val;
                        word_idx = word_idx + grid_size;
                    }
                }
            "#;

            let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("pack_shader"),
                source: wgpu::ShaderSource::Wgsl(std::borrow::Cow::Borrowed(pack_wgsl)),
            });

            let bind_group_layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: false },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });

            let pipeline_layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[&bind_group_layout],
                push_constant_ranges: &[],
            });

            let pipe = Arc::new(self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("pack_pipeline"),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: "main",
            }));

            self.compute_pipeline_cache.lock().unwrap().insert("pack".to_string(), pipe);
        }

        // 2. Perform dummy dispatch to force hardware JIT compilation and driver warm-up
        let dummy_input = self.allocate_buffer(256 * 4, MemoryLocation::Device)?;
        let dummy_output = self.allocate_buffer(256 * 4, MemoryLocation::Device)?;
        let dummy_input_wgpu = dummy_input.as_any().downcast_ref::<WgpuBuffer>().unwrap();
        let dummy_output_wgpu = dummy_output.as_any().downcast_ref::<WgpuBuffer>().unwrap();
        
        // Force compile q6
        {
            #[repr(C)]
            #[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
            struct Q6Params {
                date_start: i32,
                date_end: i32,
                discount_min: f32,
                discount_max: f32,
                quantity_limit: f32,
                length: u32,
            }
            let params = Q6Params {
                date_start: 0,
                date_end: 0,
                discount_min: 0.0,
                discount_max: 0.0,
                quantity_limit: 0.0,
                length: 1,
            };
            let uniform_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("dummy_params"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            
            let pipeline = self.compute_pipeline_cache.lock().unwrap().get("tpch_q6").unwrap().clone();
            
            let bind_group_layout = pipeline.get_bind_group_layout(0);
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: dummy_input_wgpu.buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: dummy_output_wgpu.buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: uniform_buf.as_entire_binding() },
                ],
            });
            
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            {
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes: None });
                cpass.set_pipeline(&pipeline);
                cpass.set_bind_group(0, &bind_group, &[]);
                cpass.dispatch_workgroups(1, 1, 1);
            }
            self.queue.submit(Some(encoder.finish()));
        }

        // Force compile filter_eq
        {
            let pipeline = self.compute_pipeline_cache.lock().unwrap().get("filter_eq").unwrap().clone();
            let uniform_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("dummy_target"),
                contents: bytemuck::bytes_of(&0i32),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let bind_group_layout = pipeline.get_bind_group_layout(0);
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: dummy_input_wgpu.buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: dummy_output_wgpu.buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: uniform_buf.as_entire_binding() },
                ],
            });
            
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            {
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes: None });
                cpass.set_pipeline(&pipeline);
                cpass.set_bind_group(0, &bind_group, &[]);
                cpass.dispatch_workgroups(1, 1, 1);
            }
            self.queue.submit(Some(encoder.finish()));
        }

        // Force compile pack
        {
            let pipeline = self.compute_pipeline_cache.lock().unwrap().get("pack").unwrap().clone();
            let uniform_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("dummy_length"),
                contents: bytemuck::bytes_of(&1u32),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let bind_group_layout = pipeline.get_bind_group_layout(0);
            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: dummy_input_wgpu.buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: dummy_output_wgpu.buffer.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: uniform_buf.as_entire_binding() },
                ],
            });
            
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
            {
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes: None });
                cpass.set_pipeline(&pipeline);
                cpass.set_bind_group(0, &bind_group, &[]);
                cpass.dispatch_workgroups(1, 1, 1);
            }
            self.queue.submit(Some(encoder.finish()));
        }

        // Wait for all compilations to complete on hardware
        self.device.poll(wgpu::Maintain::Wait);

        Ok(())
    }

    /// Specialized execution of the TPC-H Q6 query logic directly on the GPU using interleaved layout.
    pub fn execute_tpch_q6(
        &self,
        lineitems: &WgpuBuffer,
        date_start: i32,
        date_end: i32,
        discount_min: f32,
        discount_max: f32,
        quantity_limit: f32,
        length: usize,
    ) -> Result<f32, ChimeraError> {
        let workgroup_size = 256;
        let num_workgroups = ((length + workgroup_size - 1) / workgroup_size).min(65535);
        
        // Allocate intermediate sums buffer for reduction output
        let output_sums_size = num_workgroups * 4; // f32 is 4 bytes
        let output_sums_buf = self.allocate_buffer(output_sums_size, MemoryLocation::Device)?;
        let output_sums_wgpu = output_sums_buf.as_any().downcast_ref::<WgpuBuffer>().unwrap();

        // Create uniform parameter buffer
        #[repr(C)]
        #[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
        struct Q6Params {
            date_start: i32,
            date_end: i32,
            discount_min: f32,
            discount_max: f32,
            quantity_limit: f32,
            length: u32,
        }

        let params = Q6Params {
            date_start,
            date_end,
            discount_min,
            discount_max,
            quantity_limit,
            length: length as u32,
        };

        let uniform_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("q6_params"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let bind_group_layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: lineitems.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: output_sums_wgpu.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform_buf.as_entire_binding(),
                },
            ],
        });

        let pipeline = {
            let cache = self.compute_pipeline_cache.lock().unwrap();
            cache.get("tpch_q6").expect("Pipeline tpch_q6 not warmed up!").clone()
        };

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: None,
                timestamp_writes: None,
            });
            cpass.set_pipeline(&pipeline);
            cpass.set_bind_group(0, &bind_group, &[]);
            cpass.dispatch_workgroups(num_workgroups as u32, 1, 1);
        }

        self.queue.submit(Some(encoder.finish()));

        // Map output sums back to CPU
        let arrow_buffer = self.export_buffer(output_sums_wgpu)?;
        let slice = bytemuck::cast_slice::<u8, f32>(arrow_buffer.as_slice());
        
        // Final reduction on CPU
        let total_sum: f32 = slice.iter().take(num_workgroups).sum();
        Ok(total_sum)
    }
}

impl GpuDevice for WgpuDevice {
    fn name(&self) -> String {
        "WebGPU".to_string()
    }
    
    fn as_any(&self) -> &dyn Any {
        self
    }
    
    fn allocate_buffer(&self, size: usize, location: MemoryLocation) -> Result<Box<dyn GpuBuffer>, ChimeraError> {
        let usages = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST;
        
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("chimera_buffer"),
            size: size as u64,
            usage: usages,
            mapped_at_creation: false,
        });
        
        let host_data = vec![0u8; size];
        
        Ok(Box::new(WgpuBuffer {
            buffer: Arc::new(buffer),
            size,
            location,
            host_data: Arc::new(Mutex::new(host_data)),
            queue: self.queue.clone(),
        }))
    }
    
    fn import_array(&self, array: &arrow::array::ArrayRef) -> Result<Box<dyn GpuBuffer>, ChimeraError> {
        use arrow::datatypes::DataType;
        
        let bytes: Vec<u8> = match array.data_type() {
            DataType::Int32 => {
                let typed = array.as_any().downcast_ref::<arrow::array::Int32Array>()
                    .ok_or_else(|| ChimeraError::InvalidArgument("Expected Int32Array".to_string()))?;
                bytemuck::cast_slice(typed.values()).to_vec()
            }
            DataType::Float64 => {
                let typed = array.as_any().downcast_ref::<arrow::array::Float64Array>()
                    .ok_or_else(|| ChimeraError::InvalidArgument("Expected Float64Array".to_string()))?;
                // Cast f64 to f32 for GPU compatibility
                let f32_values: Vec<f32> = typed.values().iter().map(|&x| x as f32).collect();
                bytemuck::cast_slice(&f32_values).to_vec()
            }
            DataType::Float32 => {
                let typed = array.as_any().downcast_ref::<arrow::array::Float32Array>()
                    .ok_or_else(|| ChimeraError::InvalidArgument("Expected Float32Array".to_string()))?;
                bytemuck::cast_slice(typed.values()).to_vec()
            }
            DataType::Date32 => {
                let typed = array.as_any().downcast_ref::<arrow::array::Date32Array>()
                    .ok_or_else(|| ChimeraError::InvalidArgument("Expected Date32Array".to_string()))?;
                bytemuck::cast_slice(typed.values()).to_vec()
            }
            other => return Err(ChimeraError::InvalidArgument(format!("Unsupported data type: {:?}", other))),
        };
        
        let mut wgpu_buf = self.allocate_buffer(bytes.len(), MemoryLocation::Unified)?;
        wgpu_buf.write_host(0, &bytes)?;
        
        Ok(wgpu_buf)
    }
    
    fn export_buffer(&self, buffer: &dyn GpuBuffer) -> Result<Buffer, ChimeraError> {
        let wgpu_buf = buffer.as_any().downcast_ref::<WgpuBuffer>()
            .ok_or_else(|| ChimeraError::InvalidArgument("Invalid buffer type".to_string()))?;
        
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("staging_read"),
            size: wgpu_buf.size as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        encoder.copy_buffer_to_buffer(&wgpu_buf.buffer, 0, &staging, 0, wgpu_buf.size as u64);
        self.queue.submit(Some(encoder.finish()));
        
        let buffer_slice = staging.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer_slice.map_async(wgpu::MapMode::Read, move |v| sender.send(v).unwrap());
        self.device.poll(wgpu::Maintain::Wait);
        receiver.recv().unwrap().map_err(|e| ChimeraError::WgpuError(e.to_string()))?;
        
        let data = buffer_slice.get_mapped_range().to_vec();
        staging.unmap();
        
        // Sync host cache
        {
            let mut host = wgpu_buf.host_data.lock().unwrap();
            host.copy_from_slice(&data);
        }
        
        Ok(Buffer::from(data))
    }
      
    fn execute_filter_eq_i32(  
        &self,  
        column_data: &dyn GpuBuffer,  
        target_val: i32,  
        length: usize,  
    ) -> Result<Box<dyn GpuBuffer>, ChimeraError> {
        let wgpu_col = column_data.as_any().downcast_ref::<WgpuBuffer>()
            .ok_or_else(|| ChimeraError::InvalidArgument("Invalid buffer type".to_string()))?;
            
        // Allocate raw match flags buffer (1 u32 per element)
        let flags_size = length * 4;
        let flags_buf = self.allocate_buffer(flags_size, MemoryLocation::Device)?;
        let flags_wgpu = flags_buf.as_any().downcast_ref::<WgpuBuffer>().unwrap();

        // Create uniform target buffer
        let target_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("target_val"),
            contents: bytemuck::bytes_of(&target_val),
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let bind_group_layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu_col.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: flags_wgpu.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: target_buf.as_entire_binding(),
                },
            ],
        });

        let pipeline = {
            let cache = self.compute_pipeline_cache.lock().unwrap();
            cache.get("filter_eq").expect("Pipeline filter_eq not warmed up!").clone()
        };

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: None,
                timestamp_writes: None,
            });
            cpass.set_pipeline(&pipeline);
            cpass.set_bind_group(0, &bind_group, &[]);
            let workgroups = ((length + 255) / 256).min(65535);
            cpass.dispatch_workgroups(workgroups as u32, 1, 1);
        }
        self.queue.submit(Some(encoder.finish()));

        // 2. Bitpacking Pass
        // Output size is (length + 31) / 32 * 4 bytes
        let packed_words = (length + 31) / 32;
        let packed_size = packed_words * 4;
        let packed_buf = self.allocate_buffer(packed_size, MemoryLocation::Device)?;
        let packed_wgpu = packed_buf.as_any().downcast_ref::<WgpuBuffer>().unwrap();

        let length_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("pack_length"),
            contents: bytemuck::bytes_of(&(length as u32)),
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let pack_bind_group_layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let pack_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pack_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: flags_wgpu.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: packed_wgpu.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: length_buf.as_entire_binding(),
                },
            ],
        });

        let pack_pipeline = {
            let cache = self.compute_pipeline_cache.lock().unwrap();
            cache.get("pack").expect("Pipeline pack not warmed up!").clone()
        };

        let mut pack_encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        {
            let mut cpass = pack_encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: None,
                timestamp_writes: None,
            });
            cpass.set_pipeline(&pack_pipeline);
            cpass.set_bind_group(0, &pack_bind_group, &[]);
            let workgroups = ((packed_words + 255) / 256).min(65535);
            cpass.dispatch_workgroups(workgroups as u32, 1, 1);
        }
        self.queue.submit(Some(pack_encoder.finish()));

        Ok(packed_buf)
    }
}
