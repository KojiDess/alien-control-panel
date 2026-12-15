//! Real hardware: calls AWCCWmiMethodFunction methods in ROOT\WMI through COM.
//! Must be created and used on one thread (COM objects are not shared across threads).

use super::ThermalBackend;
use anyhow::{anyhow, Context, Result};
use std::collections::HashMap;
use windows::core::{BSTR, HSTRING, PCWSTR};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VariantClear, VariantToInt32, VARIANT, VT_BSTR, VT_I4, VT_UI4};
use windows::Win32::System::Com::*;
use windows::Win32::System::Wmi::*;

pub struct AwccWmi {
    svc: IWbemServices,
    path: BSTR,
    in_params: HashMap<String, IWbemClassObject>,
}

impl AwccWmi {
    pub fn connect() -> Result<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            // Fails harmlessly if the process already set security (RPC_E_TOO_LATE).
            let _ = CoInitializeSecurity(
                None, -1, None, None,
                RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE,
                None, EOAC_NONE, None,
            );
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)
                .context("WMI locator unavailable")?;
            let svc = locator
                .ConnectServer(&BSTR::from("ROOT\\WMI"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)
                .context("cannot open ROOT\\WMI")?;
            let _ = CoSetProxyBlanket(
                &svc, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, None,
                RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE,
            );
            let en = svc
                .ExecQuery(
                    &BSTR::from("WQL"),
                    &BSTR::from("SELECT * FROM AWCCWmiMethodFunction"),
                    WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                    None,
                )
                .context("AWCC interface not found (not an Alienware/Dell gaming laptop, or no admin rights)")?;
            let mut objs: [Option<IWbemClassObject>; 1] = [None];
            let mut got = 0u32;
            let _ = en.Next(WBEM_INFINITE, &mut objs, &mut got);
            let obj = objs[0].take().ok_or_else(|| anyhow!("AWCC interface not found (run as administrator)"))?;
            let mut v = VARIANT::default();
            obj.Get(&HSTRING::from("__PATH"), 0, &mut v, None, None)?;
            let path = if v.Anonymous.Anonymous.vt == VT_BSTR { (*v.Anonymous.Anonymous.Anonymous.bstrVal).clone() } else { BSTR::new() };
            let _ = VariantClear(&mut v);
            if path.is_empty() {
                return Err(anyhow!("AWCC interface has no object path"));
            }
            Ok(Self { svc, path, in_params: HashMap::new() })
        }
    }

    fn params_for(&mut self, method: &str) -> Result<IWbemClassObject> {
        if let Some(p) = self.in_params.get(method) {
            return Ok(p.clone());
        }
        unsafe {
            let mut class: Option<IWbemClassObject> = None;
            self.svc.GetObject(&BSTR::from("AWCCWmiMethodFunction"), WBEM_FLAG_RETURN_WBEM_COMPLETE, None, Some(&mut class), None)?;
            let class = class.ok_or_else(|| anyhow!("AWCC class missing"))?;
            let mut in_def: Option<IWbemClassObject> = None;
            let name = HSTRING::from(method);
            class.GetMethod(PCWSTR(name.as_ptr()), 0, &mut in_def, std::ptr::null_mut())?;
            let p = in_def.ok_or_else(|| anyhow!("{method} has no input"))?;
            self.in_params.insert(method.to_string(), p.clone());
            Ok(p)
        }
    }
}

impl ThermalBackend for AwccWmi {
    fn call(&mut self, method: &str, arg: u32) -> Result<u32> {
        let def = self.params_for(method)?;
        unsafe {
            let inst = def.SpawnInstance(0)?;
            // WMI carries uint32 as VT_I4
            let mut v = VARIANT::default();
            (*v.Anonymous.Anonymous).vt = VT_I4;
            (*v.Anonymous.Anonymous).Anonymous.lVal = arg as i32;
            inst.Put(&HSTRING::from("arg2"), 0, &v, 0)?;
            let mut out: Option<IWbemClassObject> = None;
            self.svc.ExecMethod(&self.path, &BSTR::from(method), WBEM_GENERIC_FLAG_TYPE(0), None, &inst, Some(&mut out), None)?;
            let out = out.ok_or_else(|| anyhow!("{method}: no result"))?;
            let mut r = VARIANT::default();
            out.Get(&HSTRING::from("argr"), 0, &mut r, None, None)?;
            let n = if r.Anonymous.Anonymous.vt == VT_UI4 {
                Ok(r.Anonymous.Anonymous.Anonymous.ulVal)
            } else {
                VariantToInt32(&r).map(|x| x as u32)
            };
            let _ = VariantClear(&mut r);
            let n = n.map_err(|e| anyhow!("{method}: bad result {e}"))?;
            Ok(n)
        }
    }
}
