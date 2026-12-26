use crate::log::log_msg;
use std::ffi::{c_void, CString};
use std::ptr;
use std::sync::Mutex;
use vitasdk_sys::psp2::common_dialog::{
    sceCommonDialogSetConfigParam, sceCommonDialogUpdate, SceCommonDialogConfigParam,
    SceCommonDialogUpdateParam,
};
use vitasdk_sys::psp2::display::{
    sceDisplaySetFrameBuf, sceDisplayWaitVblankStart, SceDisplayFrameBuf,
    SceDisplayPixelFormat, SceDisplaySetBufSync,
};
use vitasdk_sys::psp2::gxm::{
    sceGxmColorSurfaceInit, sceGxmCreateContext, sceGxmDisplayQueueAddEntry,
    sceGxmDisplayQueueFinish, sceGxmInitialize, sceGxmMapFragmentUsseMemory, sceGxmMapMemory,
    sceGxmSyncObjectCreate, SceGxmColorFormat, SceGxmColorSurface, SceGxmColorSurfaceScaleMode,
    SceGxmColorSurfaceType, SceGxmContext, SceGxmContextParams, SceGxmInitializeParams,
    SceGxmMemoryAttribFlags, SceGxmSyncObject,
};
use vitasdk_sys::psp2::kernel::sysmem::{sceKernelAllocMemBlock, sceKernelGetMemBlockBase};
use vitasdk_sys::psp2common::kernel::sysmem::{
    SCE_KERNEL_MEMBLOCK_TYPE_USER_CDRAM_RW, SCE_KERNEL_MEMBLOCK_TYPE_USER_RW_UNCACHE,
};

#[repr(C)]
struct DisplayData {
    address: *mut c_void,
}

unsafe extern "C" fn display_callback(callback_data: *const c_void) {
    let data = &*(callback_data as *const DisplayData);
    let fb = SceDisplayFrameBuf {
        size: std::mem::size_of::<SceDisplayFrameBuf>() as u32,
        base: data.address,
        pitch: 960,
        pixelformat: SceDisplayPixelFormat::SCE_DISPLAY_PIXELFORMAT_A8B8G8R8,
        width: 960,
        height: 544,
    };
    sceDisplaySetFrameBuf(&fb, SceDisplaySetBufSync::SCE_DISPLAY_SETBUF_NEXTFRAME);
    sceDisplayWaitVblankStart();
}

struct GxmState {
    _ctx: *mut SceGxmContext,
    fbs: [*mut c_void; 2],
    _surfaces: [SceGxmColorSurface; 2],
    sync_objs: [*mut SceGxmSyncObject; 2],
}

unsafe impl Send for GxmState {}

static GXM: Mutex<Option<GxmState>> = Mutex::new(None);

unsafe fn alloc_mem(name: &str, mem_type: u32, size: u32) -> *mut c_void {
    let c_name = CString::new(name).unwrap();
    let uid = sceKernelAllocMemBlock(c_name.as_ptr(), mem_type, size, ptr::null_mut());
    if uid < 0 {
        log_msg(&format!("GXM alloc {} failed: {:#x}\n", name, uid));
        return ptr::null_mut();
    }
    let mut base: *mut c_void = ptr::null_mut();
    sceKernelGetMemBlockBase(uid, &mut base);
    base
}

pub unsafe fn init_gxm(fb0: *mut u32, fb1: *mut u32, single_fb_size: usize) {
    let rw_flags = SceGxmMemoryAttribFlags::SCE_GXM_MEMORY_ATTRIB_READ
        | SceGxmMemoryAttribFlags::SCE_GXM_MEMORY_ATTRIB_WRITE;

    let mut init_params: SceGxmInitializeParams = std::mem::zeroed();
    init_params.flags = 0;
    init_params.displayQueueMaxPendingCount = 2;
    init_params.displayQueueCallback = Some(display_callback);
    init_params.displayQueueCallbackDataSize = std::mem::size_of::<DisplayData>() as u32;
    init_params.parameterBufferSize = 4 * 1024 * 1024;

    let res = sceGxmInitialize(&init_params);
    log_msg(&format!("sceGxmInitialize: {:#x}\n", res));

    let host_mem = alloc_mem("gxm_host", SCE_KERNEL_MEMBLOCK_TYPE_USER_RW_UNCACHE, 2 * 1024 * 1024);
    let vdm_ring = alloc_mem("gxm_vdm", SCE_KERNEL_MEMBLOCK_TYPE_USER_CDRAM_RW, 256 * 1024);
    let vertex_ring = alloc_mem("gxm_vtx", SCE_KERNEL_MEMBLOCK_TYPE_USER_CDRAM_RW, 2 * 1024 * 1024);
    let frag_ring = alloc_mem("gxm_frg", SCE_KERNEL_MEMBLOCK_TYPE_USER_CDRAM_RW, 512 * 1024);
    let frag_usse = alloc_mem("gxm_usse", SCE_KERNEL_MEMBLOCK_TYPE_USER_CDRAM_RW, 256 * 1024);

    let _ = sceGxmMapMemory(vdm_ring, 256 * 1024, rw_flags);
    let _ = sceGxmMapMemory(vertex_ring, 2 * 1024 * 1024, rw_flags);
    let _ = sceGxmMapMemory(frag_ring, 512 * 1024, rw_flags);

    let mut usse_offset: u32 = 0;
    let _ = sceGxmMapFragmentUsseMemory(frag_usse, 256 * 1024, &mut usse_offset);

    let _ = sceGxmMapMemory(fb0 as *mut c_void, single_fb_size as u32, rw_flags);
    let _ = sceGxmMapMemory(fb1 as *mut c_void, single_fb_size as u32, rw_flags);

    let mut ctx_params: SceGxmContextParams = std::mem::zeroed();
    ctx_params.hostMem = host_mem;
    ctx_params.hostMemSize = 2 * 1024 * 1024;
    ctx_params.vdmRingBufferMem = vdm_ring;
    ctx_params.vdmRingBufferMemSize = 256 * 1024;
    ctx_params.vertexRingBufferMem = vertex_ring;
    ctx_params.vertexRingBufferMemSize = 2 * 1024 * 1024;
    ctx_params.fragmentRingBufferMem = frag_ring;
    ctx_params.fragmentRingBufferMemSize = 512 * 1024;
    ctx_params.fragmentUsseRingBufferMem = frag_usse;
    ctx_params.fragmentUsseRingBufferMemSize = 256 * 1024;
    ctx_params.fragmentUsseRingBufferOffset = usse_offset;

    let mut ctx: *mut SceGxmContext = ptr::null_mut();
    let _ = sceGxmCreateContext(&ctx_params, &mut ctx);

    let mut surfaces: [SceGxmColorSurface; 2] = std::mem::zeroed();
    let mut sync_objs: [*mut SceGxmSyncObject; 2] = [ptr::null_mut(); 2];
    let fbs = [fb0 as *mut c_void, fb1 as *mut c_void];

    for i in 0..2 {
        let _ = sceGxmColorSurfaceInit(
            &mut surfaces[i],
            SceGxmColorFormat::SCE_GXM_COLOR_FORMAT_A8B8G8R8,
            SceGxmColorSurfaceType::SCE_GXM_COLOR_SURFACE_LINEAR,
            SceGxmColorSurfaceScaleMode::SCE_GXM_COLOR_SURFACE_SCALE_NONE,
            0,
            960,
            544,
            960,
            fbs[i],
        );
        let _ = sceGxmSyncObjectCreate(&mut sync_objs[i]);
    }

    let mut common_cfg: SceCommonDialogConfigParam = std::mem::zeroed();
    //common_cfg.language = 1;
    common_cfg.language = 20;          // SCE_SYSTEM_PARAM_LANG_MAX_VALUE (auto-detect system language)
    common_cfg.enterButtonAssign = 2;  // SCE_SYSTEM_PARAM_ENTER_BUTTON_MAX_VALUE (auto-detect X/O)
    common_cfg.sdkVersion = 0x03570011;
    let _ = sceCommonDialogSetConfigParam(&common_cfg);

    if let Ok(mut guard) = GXM.lock() {
        *guard = Some(GxmState {
            _ctx: ctx,
            fbs,
            _surfaces: surfaces,
            sync_objs,
        });
    }
}

/// Composites active dialogs and swaps the buffer through SceGxm's display queue.
pub unsafe fn swap_gxm_frame(front_idx: usize, back_idx: usize) {
    if let Ok(mut guard) = GXM.lock() {
        if let Some(gxm) = guard.as_mut() {
            let f_idx = front_idx % 2;
            let b_idx = back_idx % 2;

            let mut update_param: SceCommonDialogUpdateParam = std::mem::zeroed();
            update_param.renderTarget.colorSurfaceData = gxm.fbs[b_idx];
            update_param.renderTarget.surfaceType = 0;
            update_param.renderTarget.colorFormat = SceGxmColorFormat::SCE_GXM_COLOR_FORMAT_A8B8G8R8;
            update_param.renderTarget.width = 960;
            update_param.renderTarget.height = 544;
            update_param.renderTarget.strideInPixels = 960;
            update_param.displaySyncObject = gxm.sync_objs[b_idx];
            let _ = sceCommonDialogUpdate(&update_param);

            let display_data = DisplayData {
                address: gxm.fbs[b_idx],
            };
            let _ = sceGxmDisplayQueueAddEntry(
                gxm.sync_objs[f_idx],
                gxm.sync_objs[b_idx],
                &display_data as *const DisplayData as *const c_void,
            );
            let _ = sceGxmDisplayQueueFinish();
        }
    }
}
