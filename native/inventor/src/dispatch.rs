//! Late-bound IDispatch helpers. Everything here must run on the owning COM apartment thread.
use windows::{
    Win32::{Foundation::DISP_E_TYPEMISMATCH, System::{Com::*, Variant::*}},
    core::*,
};

const LCID: u32 = 0x0400;
const DISPID_PROPERTYPUT: i32 = -3;

fn id_of(object: &IDispatch, name: &str) -> Result<i32> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let name = PCWSTR(wide.as_ptr());
    let mut id = 0;
    unsafe { object.GetIDsOfNames(&GUID::zeroed(), &name, 1, LCID, &mut id)? };
    Ok(id)
}

/// `args` are in natural order; DISPPARAMS wants them reversed.
fn invoke(object: &IDispatch, name: &str, flags: DISPATCH_FLAGS, args: &[VARIANT]) -> Result<VARIANT> {
    let id = id_of(object, name)?;
    let mut reversed: Vec<VARIANT> = args.iter().rev().cloned().collect();
    let mut named = DISPID_PROPERTYPUT;
    let put = flags == DISPATCH_PROPERTYPUT;
    let params = DISPPARAMS {
        rgvarg: if reversed.is_empty() { std::ptr::null_mut() } else { reversed.as_mut_ptr() },
        rgdispidNamedArgs: if put { &mut named } else { std::ptr::null_mut() },
        cArgs: reversed.len() as u32,
        cNamedArgs: put as u32,
    };
    let mut result = VARIANT::default();
    unsafe {
        object.Invoke(id, &GUID::zeroed(), LCID, flags, &params, Some(&mut result), None, None)?;
    }
    Ok(result)
}

pub fn get(object: &IDispatch, name: &str) -> Result<VARIANT> {
    invoke(object, name, DISPATCH_PROPERTYGET, &[])
}
pub fn get_object(object: &IDispatch, name: &str) -> Result<IDispatch> {
    IDispatch::try_from(&get(object, name)?)
}
pub fn get_f64(object: &IDispatch, name: &str) -> Result<f64> {
    f64::try_from(&get(object, name)?)
}
pub fn get_i32(object: &IDispatch, name: &str) -> Result<i32> {
    i32::try_from(&get(object, name)?)
}
pub fn get_bool(object: &IDispatch, name: &str) -> Result<bool> {
    bool::try_from(&get(object, name)?)
}
pub fn get_string(object: &IDispatch, name: &str) -> Result<String> {
    let value = get(object, name)?;
    // SAFETY: the type tag is checked before the BSTR payload is read.
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        if inner.vt != VT_BSTR {
            return Err(Error::from(DISP_E_TYPEMISMATCH));
        }
        Ok(inner.Anonymous.bstrVal.to_string())
    }
}
pub fn put(object: &IDispatch, name: &str, value: VARIANT) -> Result<()> {
    invoke(object, name, DISPATCH_PROPERTYPUT, &[value]).map(drop)
}
pub fn call(object: &IDispatch, name: &str, args: &[VARIANT]) -> Result<VARIANT> {
    invoke(object, name, DISPATCH_METHOD, args)
}
pub fn object_arg(object: &IDispatch) -> VARIANT {
    VARIANT::from(object.clone())
}

/// Calls `Camera.GetExtents(out Width, out Height)`, which takes two BYREF doubles.
pub fn extents(camera: &IDispatch) -> Result<(f64, f64)> {
    let (mut width, mut height) = (0f64, 0f64);
    let mut args = [byref_f64(&mut width), byref_f64(&mut height)];
    let id = id_of(camera, "GetExtents")?;
    args.reverse();
    let params = DISPPARAMS {
        rgvarg: args.as_mut_ptr(),
        rgdispidNamedArgs: std::ptr::null_mut(),
        cArgs: 2,
        cNamedArgs: 0,
    };
    let mut result = VARIANT::default();
    // `width` and `height` outlive the call; the VARIANTs only borrow them.
    unsafe { camera.Invoke(id, &GUID::zeroed(), LCID, DISPATCH_METHOD, &params, Some(&mut result), None, None)? };
    std::mem::forget(args);
    Ok((width, height))
}

fn byref_f64(value: &mut f64) -> VARIANT {
    let mut variant = VARIANT::default();
    unsafe {
        let raw = &mut *(&mut variant as *mut VARIANT as *mut RawVariant);
        raw.vt = VT_BYREF.0 | VT_R8.0;
        raw.data = value as *mut f64 as usize;
    }
    variant
}

// Layout of the leading fields of a VARIANT: vt, three reserved words, then the payload union.
#[repr(C)]
struct RawVariant {
    vt: u16,
    reserved: [u16; 3],
    data: usize,
}
