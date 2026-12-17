#![allow(non_snake_case)]
//! COM server: class factory, ApplicationAddInServer and DLL exports.
use crate::{dispatch as d, host::{Host, log}};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::atomic::{AtomicI32, Ordering},
};
use windows::{
    Win32::System::Variant::VARIANT,
    Win32::{
        Foundation::*,
        System::{
            Com::*,
            LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GetModuleFileNameW, GetModuleHandleExW},
            Registry::*,
        },
        UI::WindowsAndMessaging::{KillTimer, SetTimer},
    },
    core::*,
};

const CLSID: GUID = GUID::from_u128(0x6F1D0C3E_5B7A_4E0B_9C2D_7A41E9B3D582);
const KEY: &str = "Software\\Classes\\CLSID\\{6F1D0C3E-5B7A-4E0B-9C2D-7A41E9B3D582}";
static OBJECTS: AtomicI32 = AtomicI32::new(0);
static LOCKS: AtomicI32 = AtomicI32::new(0);

thread_local! {
    // Only the host UI thread that called Activate ever touches these.
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
    static TIMER: Cell<usize> = const { Cell::new(0) };
}

#[interface("e3571293-db40-11d2-b783-0060b0f159ef")]
unsafe trait IApplicationAddInServer: IDispatch {
    unsafe fn Activate(&self, site: *mut c_void, first_time: i16) -> HRESULT;
    unsafe fn Deactivate(&self) -> HRESULT;
    unsafe fn ExecuteCommand(&self, command: i32) -> HRESULT;
    unsafe fn Automation(&self, object: *mut *mut c_void) -> HRESULT;
}

#[implement(IApplicationAddInServer)]
struct AddIn;
impl AddIn {
    fn new() -> Self {
        OBJECTS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}
impl Drop for AddIn {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
}

#[allow(non_snake_case)]
impl IDispatch_Impl for AddIn_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        log("IDispatch::GetTypeInfoCount");
        Ok(0)
    }
    fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
        log("IDispatch::GetTypeInfo");
        Err(E_NOTIMPL.into())
    }
    fn GetIDsOfNames(&self, _: *const GUID, _: *const PCWSTR, _: u32, _: u32, _: *mut i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(&self, _: i32, _: *const GUID, _: u32, _: DISPATCH_FLAGS, _: *const DISPPARAMS, _: *mut VARIANT, _: *mut EXCEPINFO, _: *mut u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

unsafe extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
    let _ = catch_unwind(|| {
        // try_borrow_mut: a re-entrant timer during a modal COM call must not double-borrow.
        HOST.with(|host| {
            if let Ok(mut host) = host.try_borrow_mut() {
                if let Some(host) = host.as_mut() {
                    host.tick();
                }
            }
        })
    });
}

fn activate(site: *mut c_void) -> Result<()> {
    let site = unsafe { IDispatch::from_raw_borrowed(&site) }.ok_or(Error::from(E_POINTER))?;
    let app = d::get_object(site, "Application")?;
    log("activate: application acquired");
    HOST.with(|host| *host.borrow_mut() = Some(Host::new(app)));
    TIMER.with(|timer| {
        let id = unsafe { SetTimer(None, 0, 16, Some(tick)) };
        log(&format!("activate: timer id {id}"));
        timer.set(id);
    });
    Ok(())
}
fn deactivate() {
    TIMER.with(|timer| {
        let id = timer.replace(0);
        if id != 0 {
            let _ = unsafe { KillTimer(None, id) };
        }
    });
    HOST.with(|host| host.borrow_mut().take());
}

#[allow(non_snake_case)]
impl IApplicationAddInServer_Impl for AddIn_Impl {
    unsafe fn Activate(&self, site: *mut c_void, _first_time: i16) -> HRESULT {
        log("Activate called");
        match catch_unwind(AssertUnwindSafe(|| activate(site))) {
            Ok(Ok(())) => S_OK,
            Ok(Err(error)) => {
                log(&format!("activation failed: {error}"));
                error.code()
            }
            Err(_) => {
                log("activation panicked");
                E_FAIL
            }
        }
    }
    unsafe fn Deactivate(&self) -> HRESULT {
        log("Deactivate called");
        let _ = catch_unwind(deactivate);
        S_OK
    }
    unsafe fn ExecuteCommand(&self, _: i32) -> HRESULT {
        log("ExecuteCommand");
        S_OK
    }
    unsafe fn Automation(&self, object: *mut *mut c_void) -> HRESULT {
        log("Automation");
        if !object.is_null() {
            unsafe { *object = std::ptr::null_mut() };
        }
        S_OK
    }
}

#[implement(IClassFactory)]
struct Factory;
#[allow(non_snake_case)]
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<'_, IUnknown>, iid: *const GUID, object: *mut *mut c_void) -> Result<()> {
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        log(&format!("CreateInstance iid={:?}", unsafe { iid.as_ref() }));
        let add_in: IUnknown = AddIn::new().into();
        let result = unsafe { add_in.query(iid, object).ok() };
        log(&format!("CreateInstance result={result:?}"));
        result
    }
    fn LockServer(&self, lock: BOOL) -> Result<()> {
        LOCKS.fetch_add(if lock.as_bool() { 1 } else { -1 }, Ordering::AcqRel);
        Ok(())
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllGetClassObject(clsid: *const GUID, iid: *const GUID, object: *mut *mut c_void) -> HRESULT {
    catch_unwind(|| unsafe {
        log(&format!("DllGetClassObject clsid={:?} iid={:?}", clsid.as_ref(), iid.as_ref()));
        if clsid.is_null() || object.is_null() || *clsid != CLSID {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory.into();
        factory.query(iid, object)
    })
    .unwrap_or(E_FAIL)
}

#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    log("DllCanUnloadNow");
    if OBJECTS.load(Ordering::Acquire) == 0 && LOCKS.load(Ordering::Acquire) == 0 { S_OK } else { S_FALSE }
}

static ANCHOR: u8 = 0;
fn module_path() -> Result<Vec<u16>> {
    let mut module = HMODULE::default();
    unsafe {
        GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, PCWSTR(&raw const ANCHOR as *const u16), &mut module)?;
    }
    let mut buffer = vec![0u16; 1024];
    let length = unsafe { GetModuleFileNameW(Some(module), &mut buffer) } as usize;
    if length == 0 || length >= buffer.len() {
        return Err(Error::from(E_FAIL));
    }
    buffer.truncate(length + 1);
    Ok(buffer)
}
fn register() -> Result<()> {
    let path = module_path()?;
    let key = HSTRING::from(format!("{KEY}\\InprocServer32"));
    let set = |name: PCWSTR, value: &[u16]| unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, &key, name, REG_SZ.0, Some(value.as_ptr().cast()), (value.len() * 2) as u32).ok()
    };
    set(PCWSTR::null(), &path)?;
    let model: Vec<u16> = "Apartment".encode_utf16().chain([0]).collect();
    set(w!("ThreadingModel"), &model)
}
#[unsafe(no_mangle)]
extern "system" fn DllRegisterServer() -> HRESULT {
    catch_unwind(|| register().map_or_else(|e| e.code(), |_| S_OK)).unwrap_or(E_FAIL)
}
#[unsafe(no_mangle)]
extern "system" fn DllUnregisterServer() -> HRESULT {
    catch_unwind(|| unsafe {
        let result = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(KEY));
        if result == ERROR_FILE_NOT_FOUND { S_OK } else { HRESULT::from_win32(result.0) }
    })
    .unwrap_or(E_FAIL)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn factory_creates_an_addin_with_the_expected_vtable() {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let mut raw = std::ptr::null_mut();
            assert_eq!(DllGetClassObject(&CLSID, &IClassFactory::IID, &mut raw), S_OK);
            let factory = IClassFactory::from_raw(raw);
            let server: IApplicationAddInServer = factory.CreateInstance(None).unwrap();
            assert_eq!(DllCanUnloadNow(), S_FALSE);
            assert_eq!(server.ExecuteCommand(1), S_OK);
            let mut automation = 1 as *mut c_void;
            assert_eq!(server.Automation(&mut automation), S_OK);
            assert!(automation.is_null());
            // A null site must fail cleanly, never crash the host.
            assert!(server.Activate(std::ptr::null_mut(), 1).is_err());
            assert_eq!(server.Deactivate(), S_OK);
            let wrong = GUID::from_u128(1);
            assert_eq!(DllGetClassObject(&wrong, &IClassFactory::IID, &mut raw), CLASS_E_CLASSNOTAVAILABLE);
            drop(server);
            assert_eq!(DllCanUnloadNow(), S_OK);
        }
    }
}
