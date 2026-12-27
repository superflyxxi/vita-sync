use crate::ui::refresh_screen;
use std::time::Duration;
use vitasdk_sys::psp2::common_dialog::SceCommonDialogStatus;
use vitasdk_sys::psp2::ime_dialog::{
    sceImeDialogGetResult, sceImeDialogGetStatus, sceImeDialogInit, sceImeDialogTerm,
    SceImeDialogButton, SceImeDialogParam, SceImeDialogResult, SCE_IME_DIALOG_MAX_TEXT_LENGTH,
};

const SCE_COMMON_DIALOG_MAGIC_NUMBER: u32 = 0xC0D1A109;
const PSP2_SDK_VERSION: u32 = 0x03570011;

fn str_to_utf16(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = s.encode_utf16().collect();
    v.push(0);
    v
}

pub fn open_system_keyboard(title: &str, initial_text: &str, max_len: u32) -> Option<String> {
    let title_utf16 = str_to_utf16(title);
    let mut initial_utf16 = str_to_utf16(initial_text);
    let mut input_buf = vec![0u16; (SCE_IME_DIALOG_MAX_TEXT_LENGTH + 1) as usize];

    unsafe {
        // Exact equivalent of VitaSDK's sceImeDialogParamInit(&param)
        let mut param: SceImeDialogParam = std::mem::zeroed();
        let common_addr = (&param.commonParam as *const _ as usize) as u32;
        param.commonParam.magic = SCE_COMMON_DIALOG_MAGIC_NUMBER.wrapping_add(common_addr);
        param.sdkVersion = PSP2_SDK_VERSION;

        param.maxTextLength = max_len.min(SCE_IME_DIALOG_MAX_TEXT_LENGTH);
        param.title = title_utf16.as_ptr();
        param.initialText = if initial_text.is_empty() {
            std::ptr::null_mut()
        } else {
            initial_utf16.as_mut_ptr()
        };
        param.inputTextBuffer = input_buf.as_mut_ptr();

        let init_res = sceImeDialogInit(&param);
        if init_res < 0 {
            return None;
        }

        let mut result_text: Option<String> = None;

        loop {
            refresh_screen();

            let status = sceImeDialogGetStatus();
            if status == SceCommonDialogStatus::SCE_COMMON_DIALOG_STATUS_FINISHED {
                let mut res: SceImeDialogResult = std::mem::zeroed();
                sceImeDialogGetResult(&mut res);

                if res.button == (SceImeDialogButton::SCE_IME_DIALOG_BUTTON_ENTER as i32) {
                    let end = input_buf.iter().position(|&c| c == 0).unwrap_or(input_buf.len());
                    result_text = Some(String::from_utf16_lossy(&input_buf[..end]));
                }
                break;
            }

            std::thread::sleep(Duration::from_millis(16));
        }

        sceImeDialogTerm();
        result_text
    }
}
