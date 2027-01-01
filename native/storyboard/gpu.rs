//! Draws textured quads into an image in memory. GPUI cannot rotate, tint or add up images.
use super::scene::Quad;
use anyhow::{Context, Result};
use image::{RgbaImage, imageops};
use std::{
    ops::Range,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
/// A driver that takes longer than this hangs.
const TIMEOUT: Duration = Duration::from_secs(10);

/// An image on the GPU.
pub(super) struct Texture {
    bind_group: wgpu::BindGroup,
    texture: wgpu::Texture,
    pub size: [f32; 2],
    pub bytes: u64,
}

/// Creates textures from any thread.
#[derive(Clone)]
pub(super) struct Uploader {
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

pub(super) struct Gpu {
    uploader: Uploader,
    pipeline: wgpu::RenderPipeline,
    quads: wgpu::Buffer,
    target: Option<Target>,
    error: Arc<Mutex<Option<String>>>,
}

struct Target {
    texture: wgpu::Texture,
    readback: wgpu::Buffer,
    stride: u32,
}

impl Uploader {
    /// Expects premultiplied colors. Smaller copies keep shrunken images smooth.
    pub fn upload(&self, image: RgbaImage) -> Option<Texture> {
        let (width, height) = image.dimensions();
        let limit = self.device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width.max(height) > limit {
            return None;
        }
        let levels = width.max(height).ilog2() + 1;
        let texture = self.texture(width, height, levels, wgpu::TextureFormat::Rgba8Unorm);
        let mut bytes = 0;
        let mut image = image;
        for level in 0..levels {
            if level > 0 {
                let (width, height) = image.dimensions();
                image = imageops::thumbnail(&image, (width / 2).max(1), (height / 2).max(1));
            }
            let (width, height) = image.dimensions();
            self.write(&texture, level, width, height, &image);
            bytes += image.len() as u64;
        }
        Some(Texture {
            bind_group: self.bind(&texture),
            texture,
            size: [width as f32, height as f32],
            bytes,
        })
    }

    /// Puts opaque BGRA pixels into `slot`, reusing its texture when the size still fits.
    pub fn replace(&self, slot: &mut Option<Texture>, size: [u32; 2], pixels: &[u8]) {
        let [width, height] = size;
        let fits = |texture: &Texture| [texture.texture.width(), texture.texture.height()] == size;
        let texture = match slot.take().filter(fits) {
            Some(texture) => texture,
            None => {
                let texture = self.texture(width, height, 1, FORMAT);
                Texture {
                    bind_group: self.bind(&texture),
                    texture,
                    size: [width as f32, height as f32],
                    bytes: pixels.len() as u64,
                }
            }
        };
        self.write(&texture.texture, 0, width, height, pixels);
        *slot = Some(texture);
    }

    fn texture(
        &self,
        width: u32,
        height: u32,
        levels: u32,
        format: wgpu::TextureFormat,
    ) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("storyboard_image"),
            size: extent(width, height),
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }

    fn write(&self, texture: &wgpu::Texture, level: u32, width: u32, height: u32, pixels: &[u8]) {
        let destination = wgpu::TexelCopyTextureInfo {
            mip_level: level,
            ..texture.as_image_copy()
        };
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: None,
        };
        self.queue
            .write_texture(destination, pixels, layout, extent(width, height));
    }

    fn bind(&self, texture: &wgpu::Texture) -> wgpu::BindGroup {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("storyboard_image"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }
}

impl Gpu {
    pub fn new() -> Result<Self> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            flags: wgpu::InstanceFlags::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            backend_options: wgpu::BackendOptions::default(),
            display: None,
        });
        let adapter = gpui::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            // Music often plays in the background, so leave a laptop's second GPU asleep.
            power_preference: wgpu::PowerPreference::LowPower,
            ..Default::default()
        }))
        .context("no suitable graphics device")?;
        let limits = adapter.limits();
        let (device, queue) = gpui::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("storyboard"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(limits),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))?;
        let error = Arc::new(Mutex::new(None));
        let uncaptured = error.clone();
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            uncaptured.lock().unwrap().get_or_insert(error.to_string());
        }));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("storyboard"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("storyboard"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let pipeline = pipeline(&device, &layout);
        let quads = buffer(&device, 1024 * size_of::<Quad>() as u64, QUADS);
        Ok(Self {
            uploader: Uploader {
                device,
                queue,
                layout,
                sampler,
            },
            pipeline,
            quads,
            target: None,
            error,
        })
    }

    pub fn uploader(&self) -> &Uploader {
        &self.uploader
    }

    /// Draws `quads`, which are in clip space, over black. Each batch draws a range of them
    /// with one texture within a clip rectangle: its left, top, width and height in pixels.
    /// Returns opaque BGRA pixels.
    pub fn draw(
        &mut self,
        [width, height]: [u32; 2],
        quads: &[Quad],
        batches: &[(&Texture, Range<u32>, [u32; 4])],
    ) -> Result<Vec<u8>> {
        let Uploader { device, queue, .. } = &self.uploader;
        let bytes: &[u8] = bytemuck::cast_slice(quads);
        if self.quads.size() < bytes.len() as u64 {
            self.quads = buffer(device, bytes.len().next_power_of_two() as u64, QUADS);
        }
        queue.write_buffer(&self.quads, 0, bytes);
        let fits = |target: &Target| target.texture.size() == extent(width, height);
        let target = match self.target.take().filter(fits) {
            Some(target) => self.target.insert(target),
            None => self.target.insert(Target::new(device, width, height)),
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let view = target.texture.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("storyboard"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, self.quads.slice(..));
            for (texture, range, [x, y, width, height]) in batches {
                pass.set_bind_group(0, &texture.bind_group, &[]);
                pass.set_scissor_rect(*x, *y, *width, *height);
                pass.draw(0..4, range.clone());
            }
        }
        encoder.copy_texture_to_buffer(
            target.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &target.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.stride),
                    rows_per_image: None,
                },
            },
            extent(width, height),
        );
        let submission = queue
            .submit([encoder.finish()])
            .context("drawing did not start")?;
        let (sender, mapped) = mpsc::channel();
        let slice = target.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device.poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(TIMEOUT),
        })?;
        if let Some(error) = self.error.lock().unwrap().take() {
            anyhow::bail!(error);
        }
        mapped.recv_timeout(TIMEOUT)??;
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for row in slice
            .get_mapped_range()?
            .chunks_exact(target.stride as usize)
        {
            pixels.extend_from_slice(&row[..width as usize * 4]);
        }
        target.readback.unmap();
        Ok(pixels)
    }
}

impl Target {
    fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let usage = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ;
        Self {
            texture: device.create_texture(&wgpu::TextureDescriptor {
                label: Some("storyboard_target"),
                size: extent(width, height),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            }),
            readback: buffer(device, u64::from(stride) * u64::from(height), usage),
            stride,
        }
    }
}

const QUADS: wgpu::BufferUsages = wgpu::BufferUsages::VERTEX.union(wgpu::BufferUsages::COPY_DST);

fn buffer(device: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("storyboard"),
        size,
        usage,
        mapped_at_creation: false,
    })
}

fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn pipeline(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::include_wgsl!("shader.wgsl"));
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("storyboard"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let attributes = wgpu::vertex_attr_array![
        0 => Float32x2, 1 => Float32x2, 2 => Float32x2, 3 => Float32x4
    ];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("storyboard"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vertex"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Quad>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attributes,
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fragment"),
            targets: &[Some(wgpu::ColorTargetState {
                format: FORMAT,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}
