use std::{
    fs::{File, OpenOptions},
    os::fd::AsRawFd,
    ptr::NonNull,
};

const FBIOGET_VSCREENINFO: libc::c_ulong = 0x4600;
const FBIOGET_FSCREENINFO: libc::c_ulong = 0x4602;
const GRAYSCALE_8BIT_INVERTED: u32 = 2;

const TEMP_USE_AMBIENT: i32 = 0x1000;
const UPDATE_MODE_PARTIAL: u32 = 0;
const UPDATE_MODE_FULL: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waveform {
    Auto,
    Gc16,
}

impl Waveform {
    const fn to_mtk(self) -> u32 {
        match self {
            Self::Auto => 257,
            Self::Gc16 => 2,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FbInfo {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub bpp: u32,
    pub inverted_grayscale: bool,
    pub id: String,
}

#[repr(C)]
#[derive(Default)]
struct FbBitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

#[repr(C)]
#[derive(Default)]
struct FbVarScreenInfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: FbBitfield,
    green: FbBitfield,
    blue: FbBitfield,
    transp: FbBitfield,
    nonstd: u32,
    activate: u32,
    height: u32,
    width: u32,
    accel_flags: u32,
    pixclock: u32,
    left_margin: u32,
    right_margin: u32,
    upper_margin: u32,
    lower_margin: u32,
    hsync_len: u32,
    vsync_len: u32,
    sync: u32,
    vmode: u32,
    rotate: u32,
    colorspace: u32,
    reserved: [u32; 4],
}

#[repr(C)]
#[derive(Default)]
struct FbFixScreenInfo {
    id: [u8; 16],
    smem_start: libc::c_ulong,
    smem_len: u32,
    kind: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: libc::c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

#[repr(C)]
#[derive(Default)]
struct MxcfbRect {
    top: u32,
    left: u32,
    width: u32,
    height: u32,
}

#[repr(C)]
#[derive(Default)]
struct MxcfbAltBufferData {
    phys_addr: u32,
    width: u32,
    height: u32,
    alt_update_region: MxcfbRect,
}

#[repr(C)]
#[derive(Default)]
struct MxcfbSwipeData {
    direction: u32,
    steps: u32,
}

#[repr(C)]
#[derive(Default)]
struct MxcfbUpdateDataMtk {
    update_region: MxcfbRect,
    waveform_mode: u32,
    update_mode: u32,
    update_marker: u32,
    temp: i32,
    flags: u32,
    dither_mode: i32,
    quant_bit: i32,
    alt_buffer_data: MxcfbAltBufferData,
    swipe_data: MxcfbSwipeData,
    hist_bw_waveform_mode: u32,
    hist_gray_waveform_mode: u32,
    ts_pxp: u32,
    ts_epdc: u32,
}

pub struct KindleFb {
    file: File,
    ptr: NonNull<u8>,
    len: usize,
    info: FbInfo,
    marker: u32,
}

impl KindleFb {
    pub fn open() -> std::io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open("/dev/fb0")?;
        let fd = file.as_raw_fd();

        let mut vinfo = FbVarScreenInfo::default();
        let mut finfo = FbFixScreenInfo::default();
        // safety: ioctl populates FbVarScreenInfo and FbFixScreenInfo
        unsafe {
            if libc::ioctl(fd, FBIOGET_VSCREENINFO as _, &mut vinfo) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::ioctl(fd, FBIOGET_FSCREENINFO as _, &mut finfo) < 0 {
                return Err(std::io::Error::last_os_error());
            }
        }

        let len = finfo.smem_len as usize;
        // safety: mmap maps /dev/fb0 for the lifetime of KindleFb
        let mapped = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                0,
            )
        };
        if mapped == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        let ptr = NonNull::new(mapped.cast::<u8>())
            .ok_or_else(|| std::io::Error::other("mmap returned null"))?;

        let id_len = finfo.id.iter().position(|&b| b == 0).unwrap_or(finfo.id.len());
        let id = String::from_utf8_lossy(&finfo.id[..id_len]).into_owned();

        Ok(Self {
            file,
            ptr,
            len,
            info: FbInfo {
                width: vinfo.xres,
                height: vinfo.yres,
                stride: finfo.line_length,
                bpp: vinfo.bits_per_pixel,
                inverted_grayscale: vinfo.grayscale == GRAYSCALE_8BIT_INVERTED,
                id,
            },
            marker: 1,
        })
    }

    pub fn info(&self) -> &FbInfo {
        &self.info
    }

    pub fn ptr(&self) -> NonNull<u8> {
        self.ptr
    }

    pub fn refresh(
        &mut self,
        region: (u32, u32, u32, u32),
        waveform: Waveform,
        flashing: bool,
        inverted: bool,
    ) -> std::io::Result<()> {
        let (top, left, width, height) = region;
        let left = left.min(self.info.width);
        let top = top.min(self.info.height);
        let width = width.min(self.info.width - left);
        let height = height.min(self.info.height - top);
        if width == 0 || height == 0 {
            return Ok(());
        }
        let marker = self.marker;
        self.marker = self.marker.wrapping_add(1).max(1);

        let update = MxcfbUpdateDataMtk {
            update_region: MxcfbRect {
                top,
                left,
                width,
                height,
            },
            waveform_mode: waveform.to_mtk(),
            update_mode: if flashing {
                UPDATE_MODE_FULL
            } else {
                UPDATE_MODE_PARTIAL
            },
            update_marker: marker,
            temp: TEMP_USE_AMBIENT,
            flags: if inverted { 0x01 } else { 0 },
            ..MxcfbUpdateDataMtk::default()
        };

        // _IOW('F', 0x2E, struct mxcfb_update_data_mtk)
        let ioctl_num: libc::c_ulong = (1u64 << 30) as libc::c_ulong
            | ((core::mem::size_of::<MxcfbUpdateDataMtk>() as libc::c_ulong) << 16)
            | ((b'F' as libc::c_ulong) << 8)
            | 0x2E;

        // safety: ioctl reads valid MxcfbUpdateDataMtk
        let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), ioctl_num as _, &update) };
        if rc < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for KindleFb {
    fn drop(&mut self) {
        // safety: unmap matches mmap in open
        unsafe {
            libc::munmap(self.ptr.as_ptr().cast(), self.len);
        }
    }
}
