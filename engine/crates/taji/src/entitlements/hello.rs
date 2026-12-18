pub struct CryptographicBuffer;
impl CryptographicBuffer {
    pub fn CreateFromByteArray(value: &[u8]) -> windows_core::Result<IBuffer> {
        Self::ICryptographicBufferStatics(|this| unsafe {
            let mut result__ = core::mem::zeroed();
            (windows_core::Interface::vtable(this).CreateFromByteArray)(
                windows_core::Interface::as_raw(this),
                value.len().try_into().unwrap(),
                value.as_ptr(),
                &mut result__,
            )
            .and_then(|| windows_core::imp::from_abi(result__))
        })
    }
    pub fn CopyToByteArray<P0>(
        buffer: P0,
        value: &mut windows_core::Array<u8>,
    ) -> windows_core::Result<()>
    where
        P0: windows_core::Param<IBuffer>,
    {
        value.clear();
        Self::ICryptographicBufferStatics(|this| unsafe {
            (windows_core::Interface::vtable(this).CopyToByteArray)(
                windows_core::Interface::as_raw(this),
                buffer.param().abi(),
                value.set_abi_len(),
                value as *mut _ as _,
            )
            .ok()
        })
    }
    fn ICryptographicBufferStatics<
        R,
        F: FnOnce(&ICryptographicBufferStatics) -> windows_core::Result<R>,
    >(
        callback: F,
    ) -> windows_core::Result<R> {
        static SHARED: windows_core::imp::FactoryCache<
            CryptographicBuffer,
            ICryptographicBufferStatics,
        > = windows_core::imp::FactoryCache::new();
        SHARED.call(callback)
    }
}
impl windows_core::RuntimeName for CryptographicBuffer {
    const NAME: &'static str = "Windows.Security.Cryptography.CryptographicBuffer";
}
pub type HWND = *mut HWND__;
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HWND__ {
    pub unused: i32,
}
windows_core::imp::define_winrt_interface!(
    IBuffer,
    IBuffer_Vtbl,
    0x905a0fe0_bc53_11df_8c49_001e4fc686da
);
windows_core::imp::interface_hierarchy!(
    IBuffer,
    windows_core::IUnknown,
    windows_core::IInspectable
);
#[repr(C)]
pub struct IBuffer_Vtbl {
    pub base__: windows_core::IInspectable_Vtbl,
}
windows_core::imp::define_winrt_interface!(
    ICryptographicBufferStatics,
    ICryptographicBufferStatics_Vtbl,
    0x320b7e22_3cb0_4cdf_8663_1d28910065eb
);
#[repr(C)]
pub struct ICryptographicBufferStatics_Vtbl {
    pub base__: windows_core::IInspectable_Vtbl,
    Compare: usize,
    GenerateRandom: usize,
    GenerateRandomNumber: usize,
    pub CreateFromByteArray: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        u32,
        *const u8,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
    pub CopyToByteArray: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut core::ffi::c_void,
        *mut u32,
        *mut *mut u8,
    ) -> windows_core::HRESULT,
}
pub type IID = windows_core::GUID;
windows_core::imp::define_winrt_interface!(
    IKeyCredential,
    IKeyCredential_Vtbl,
    0x9585ef8d_457b_4847_b11a_fa960bbdb138
);
#[repr(C)]
pub struct IKeyCredential_Vtbl {
    pub base__: windows_core::IInspectable_Vtbl,
}
windows_core::imp::define_winrt_interface!(
    IKeyCredentialManagerCreateWithWindowStatics,
    IKeyCredentialManagerCreateWithWindowStatics_Vtbl,
    0x30b1b9c9_61ef_43e8_88ac_cc433b38d1a6
);
#[repr(C)]
pub struct IKeyCredentialManagerCreateWithWindowStatics_Vtbl {
    pub base__: windows_core::IInspectable_Vtbl,
    pub RequestCreateForWindowAsync: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        WindowId,
        *mut core::ffi::c_void,
        KeyCredentialCreationOption,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
}
windows_core::imp::define_winrt_interface!(
    IKeyCredentialManagerStatics,
    IKeyCredentialManagerStatics_Vtbl,
    0x6aac468b_0ef1_4ce0_8290_4106da6a63b5
);
#[repr(C)]
pub struct IKeyCredentialManagerStatics_Vtbl {
    pub base__: windows_core::IInspectable_Vtbl,
    pub IsSupportedAsync: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
    RenewAttestationAsync: usize,
    RequestCreateAsync: usize,
    pub OpenAsync: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
}
windows_core::imp::define_winrt_interface!(
    IKeyCredentialOperationResult,
    IKeyCredentialOperationResult_Vtbl,
    0xf53786c1_5261_4cdd_976d_cc909ac71620
);
impl IKeyCredentialOperationResult {
    pub fn Result(&self) -> windows_core::Result<IBuffer> {
        unsafe {
            let mut result__ = core::mem::zeroed();
            (windows_core::Interface::vtable(self).Result)(
                windows_core::Interface::as_raw(self),
                &mut result__,
            )
            .and_then(|| windows_core::imp::from_abi(result__))
        }
    }
    pub fn Status(&self) -> windows_core::Result<KeyCredentialStatus> {
        unsafe {
            let mut result__ = core::mem::zeroed();
            (windows_core::Interface::vtable(self).Status)(
                windows_core::Interface::as_raw(self),
                &mut result__,
            )
            .map(|| result__)
        }
    }
}
#[repr(C)]
pub struct IKeyCredentialOperationResult_Vtbl {
    pub base__: windows_core::IInspectable_Vtbl,
    pub Result: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
    pub Status: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut KeyCredentialStatus,
    ) -> windows_core::HRESULT,
}
windows_core::imp::define_winrt_interface!(
    IKeyCredentialRetrievalResult,
    IKeyCredentialRetrievalResult_Vtbl,
    0x58cd7703_8d87_4249_9b58_f6598cc9644e
);
impl IKeyCredentialRetrievalResult {
    pub fn Credential(&self) -> windows_core::Result<KeyCredential> {
        unsafe {
            let mut result__ = core::mem::zeroed();
            (windows_core::Interface::vtable(self).Credential)(
                windows_core::Interface::as_raw(self),
                &mut result__,
            )
            .and_then(|| windows_core::imp::from_abi(result__))
        }
    }
    pub fn Status(&self) -> windows_core::Result<KeyCredentialStatus> {
        unsafe {
            let mut result__ = core::mem::zeroed();
            (windows_core::Interface::vtable(self).Status)(
                windows_core::Interface::as_raw(self),
                &mut result__,
            )
            .map(|| result__)
        }
    }
}
#[repr(C)]
pub struct IKeyCredentialRetrievalResult_Vtbl {
    pub base__: windows_core::IInspectable_Vtbl,
    pub Credential: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
    pub Status: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut KeyCredentialStatus,
    ) -> windows_core::HRESULT,
}
windows_core::imp::define_winrt_interface!(
    IKeyCredentialWithWindow,
    IKeyCredentialWithWindow_Vtbl,
    0x050deb3b_b19c_4635_9df6_5650d66c62b1
);
impl IKeyCredentialWithWindow {
    pub fn RequestSignForWindowAsync<P1>(
        &self,
        window: WindowId,
        data: P1,
    ) -> windows_core::Result<windows_future::IAsyncOperation<KeyCredentialOperationResult>>
    where
        P1: windows_core::Param<IBuffer>,
    {
        unsafe {
            let mut result__ = core::mem::zeroed();
            (windows_core::Interface::vtable(self).RequestSignForWindowAsync)(
                windows_core::Interface::as_raw(self),
                window,
                data.param().abi(),
                &mut result__,
            )
            .and_then(|| windows_core::imp::from_abi(result__))
        }
    }
}
#[repr(C)]
pub struct IKeyCredentialWithWindow_Vtbl {
    pub base__: windows_core::IInspectable_Vtbl,
    pub RequestSignForWindowAsync: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        WindowId,
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
}
windows_core::imp::define_interface!(
    IUserConsentVerifierInterop,
    IUserConsentVerifierInterop_Vtbl,
    0x39e050c3_4e74_441a_8dc0_b81104df949c,
    inspectable
);
windows_core::imp::interface_hierarchy!(
    IUserConsentVerifierInterop,
    windows_core::IUnknown,
    windows_core::IInspectable
);
impl IUserConsentVerifierInterop {
    pub unsafe fn RequestVerificationForWindowAsync<T>(
        &self,
        appwindow: HWND,
        message: &windows_core::HSTRING,
    ) -> windows_core::Result<T>
    where
        T: windows_core::Interface,
    {
        let mut result__ = core::ptr::null_mut();
        unsafe {
            (windows_core::Interface::vtable(self).RequestVerificationForWindowAsync)(
                windows_core::Interface::as_raw(self),
                appwindow,
                core::mem::transmute_copy(message),
                &T::IID,
                &mut result__,
            )
            .and_then(|| windows_core::imp::from_abi(result__))
        }
    }
}
#[repr(C)]
pub struct IUserConsentVerifierInterop_Vtbl {
    pub base__: windows_core::IInspectable_Vtbl,
    pub RequestVerificationForWindowAsync: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        HWND,
        *mut core::ffi::c_void,
        *const IID,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
}
windows_core::imp::define_winrt_interface!(
    IUserConsentVerifierStatics,
    IUserConsentVerifierStatics_Vtbl,
    0xaf4f3f91_564c_4ddc_b8b5_973447627c65
);
#[repr(C)]
pub struct IUserConsentVerifierStatics_Vtbl {
    pub base__: windows_core::IInspectable_Vtbl,
    pub CheckAvailabilityAsync: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *mut *mut core::ffi::c_void,
    ) -> windows_core::HRESULT,
}
#[repr(transparent)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyCredential(windows_core::IUnknown);
windows_core::imp::interface_hierarchy!(
    KeyCredential,
    windows_core::IUnknown,
    windows_core::IInspectable
);
impl windows_core::RuntimeType for KeyCredential {
    const SIGNATURE: windows_core::imp::ConstBuffer =
        windows_core::imp::ConstBuffer::for_class::<Self, IKeyCredential>();
}
unsafe impl windows_core::Interface for KeyCredential {
    type Vtable = <IKeyCredential as windows_core::Interface>::Vtable;
    const IID: windows_core::GUID = <IKeyCredential as windows_core::Interface>::IID;
    const INSPECTABLE: bool = true;
}
impl core::ops::Deref for KeyCredential {
    type Target = IKeyCredential;
    fn deref(&self) -> &Self::Target {
        unsafe { core::mem::transmute(self) }
    }
}
impl windows_core::RuntimeName for KeyCredential {
    const NAME: &'static str = "Windows.Security.Credentials.KeyCredential";
}
unsafe impl Send for KeyCredential {}
unsafe impl Sync for KeyCredential {}
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct KeyCredentialCreationOption(pub i32);
impl KeyCredentialCreationOption {
    pub const ReplaceExisting: Self = Self(0);
    pub const FailIfExists: Self = Self(1);
}
impl windows_core::imp::TypeKind for KeyCredentialCreationOption {
    type TypeKind = windows_core::imp::CopyType;
}
impl windows_core::RuntimeType for KeyCredentialCreationOption {
    const SIGNATURE: windows_core::imp::ConstBuffer = windows_core::imp::ConstBuffer::from_slice(
        b"enum(Windows.Security.Credentials.KeyCredentialCreationOption;i4)",
    );
    const NAME: windows_core::imp::ConstBuffer = windows_core::imp::ConstBuffer::from_slice(
        b"Windows.Security.Credentials.KeyCredentialCreationOption",
    );
}
pub struct KeyCredentialManager;
impl KeyCredentialManager {
    pub fn RequestCreateForWindowAsync(
        window: WindowId,
        name: &str,
        option: KeyCredentialCreationOption,
    ) -> windows_core::Result<windows_future::IAsyncOperation<KeyCredentialRetrievalResult>> {
        Self::IKeyCredentialManagerCreateWithWindowStatics(|this| unsafe {
            let mut result__ = core::mem::zeroed();
            (windows_core::Interface::vtable(this).RequestCreateForWindowAsync)(
                windows_core::Interface::as_raw(this),
                window,
                core::mem::transmute_copy(&windows_core::HSTRING::from(name)),
                option,
                &mut result__,
            )
            .and_then(|| windows_core::imp::from_abi(result__))
        })
    }
    pub fn IsSupportedAsync() -> windows_core::Result<windows_future::IAsyncOperation<bool>> {
        Self::IKeyCredentialManagerStatics(|this| unsafe {
            let mut result__ = core::mem::zeroed();
            (windows_core::Interface::vtable(this).IsSupportedAsync)(
                windows_core::Interface::as_raw(this),
                &mut result__,
            )
            .and_then(|| windows_core::imp::from_abi(result__))
        })
    }
    pub fn OpenAsync(
        name: &str,
    ) -> windows_core::Result<windows_future::IAsyncOperation<KeyCredentialRetrievalResult>> {
        Self::IKeyCredentialManagerStatics(|this| unsafe {
            let mut result__ = core::mem::zeroed();
            (windows_core::Interface::vtable(this).OpenAsync)(
                windows_core::Interface::as_raw(this),
                core::mem::transmute_copy(&windows_core::HSTRING::from(name)),
                &mut result__,
            )
            .and_then(|| windows_core::imp::from_abi(result__))
        })
    }
    fn IKeyCredentialManagerCreateWithWindowStatics<
        R,
        F: FnOnce(&IKeyCredentialManagerCreateWithWindowStatics) -> windows_core::Result<R>,
    >(
        callback: F,
    ) -> windows_core::Result<R> {
        static SHARED: windows_core::imp::FactoryCache<
            KeyCredentialManager,
            IKeyCredentialManagerCreateWithWindowStatics,
        > = windows_core::imp::FactoryCache::new();
        SHARED.call(callback)
    }
    fn IKeyCredentialManagerStatics<
        R,
        F: FnOnce(&IKeyCredentialManagerStatics) -> windows_core::Result<R>,
    >(
        callback: F,
    ) -> windows_core::Result<R> {
        static SHARED: windows_core::imp::FactoryCache<
            KeyCredentialManager,
            IKeyCredentialManagerStatics,
        > = windows_core::imp::FactoryCache::new();
        SHARED.call(callback)
    }
}
impl windows_core::RuntimeName for KeyCredentialManager {
    const NAME: &'static str = "Windows.Security.Credentials.KeyCredentialManager";
}
#[repr(transparent)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyCredentialOperationResult(windows_core::IUnknown);
windows_core::imp::interface_hierarchy!(
    KeyCredentialOperationResult,
    windows_core::IUnknown,
    windows_core::IInspectable
);
impl windows_core::RuntimeType for KeyCredentialOperationResult {
    const SIGNATURE: windows_core::imp::ConstBuffer =
        windows_core::imp::ConstBuffer::for_class::<Self, IKeyCredentialOperationResult>();
}
unsafe impl windows_core::Interface for KeyCredentialOperationResult {
    type Vtable = <IKeyCredentialOperationResult as windows_core::Interface>::Vtable;
    const IID: windows_core::GUID = <IKeyCredentialOperationResult as windows_core::Interface>::IID;
    const INSPECTABLE: bool = true;
}
impl core::ops::Deref for KeyCredentialOperationResult {
    type Target = IKeyCredentialOperationResult;
    fn deref(&self) -> &Self::Target {
        unsafe { core::mem::transmute(self) }
    }
}
impl windows_core::RuntimeName for KeyCredentialOperationResult {
    const NAME: &'static str = "Windows.Security.Credentials.KeyCredentialOperationResult";
}
unsafe impl Send for KeyCredentialOperationResult {}
unsafe impl Sync for KeyCredentialOperationResult {}
#[repr(transparent)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeyCredentialRetrievalResult(windows_core::IUnknown);
windows_core::imp::interface_hierarchy!(
    KeyCredentialRetrievalResult,
    windows_core::IUnknown,
    windows_core::IInspectable
);
impl windows_core::RuntimeType for KeyCredentialRetrievalResult {
    const SIGNATURE: windows_core::imp::ConstBuffer =
        windows_core::imp::ConstBuffer::for_class::<Self, IKeyCredentialRetrievalResult>();
}
unsafe impl windows_core::Interface for KeyCredentialRetrievalResult {
    type Vtable = <IKeyCredentialRetrievalResult as windows_core::Interface>::Vtable;
    const IID: windows_core::GUID = <IKeyCredentialRetrievalResult as windows_core::Interface>::IID;
    const INSPECTABLE: bool = true;
}
impl core::ops::Deref for KeyCredentialRetrievalResult {
    type Target = IKeyCredentialRetrievalResult;
    fn deref(&self) -> &Self::Target {
        unsafe { core::mem::transmute(self) }
    }
}
impl windows_core::RuntimeName for KeyCredentialRetrievalResult {
    const NAME: &'static str = "Windows.Security.Credentials.KeyCredentialRetrievalResult";
}
unsafe impl Send for KeyCredentialRetrievalResult {}
unsafe impl Sync for KeyCredentialRetrievalResult {}
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct KeyCredentialStatus(pub i32);
impl KeyCredentialStatus {
    pub const Success: Self = Self(0);
    pub const UnknownError: Self = Self(1);
    pub const NotFound: Self = Self(2);
    pub const UserCanceled: Self = Self(3);
    pub const UserPrefersPassword: Self = Self(4);
    pub const CredentialAlreadyExists: Self = Self(5);
    pub const SecurityDeviceLocked: Self = Self(6);
    pub const AlgorithmNotSupported: Self = Self(7);
}
impl windows_core::imp::TypeKind for KeyCredentialStatus {
    type TypeKind = windows_core::imp::CopyType;
}
impl windows_core::RuntimeType for KeyCredentialStatus {
    const SIGNATURE: windows_core::imp::ConstBuffer = windows_core::imp::ConstBuffer::from_slice(
        b"enum(Windows.Security.Credentials.KeyCredentialStatus;i4)",
    );
    const NAME: windows_core::imp::ConstBuffer = windows_core::imp::ConstBuffer::from_slice(
        b"Windows.Security.Credentials.KeyCredentialStatus",
    );
}
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UserConsentVerificationResult(pub i32);
impl UserConsentVerificationResult {
    pub const Verified: Self = Self(0);
    pub const DeviceNotPresent: Self = Self(1);
    pub const NotConfiguredForUser: Self = Self(2);
    pub const DisabledByPolicy: Self = Self(3);
    pub const DeviceBusy: Self = Self(4);
    pub const RetriesExhausted: Self = Self(5);
    pub const Canceled: Self = Self(6);
}
impl windows_core::imp::TypeKind for UserConsentVerificationResult {
    type TypeKind = windows_core::imp::CopyType;
}
impl windows_core::RuntimeType for UserConsentVerificationResult {
    const SIGNATURE: windows_core::imp::ConstBuffer = windows_core::imp::ConstBuffer::from_slice(
        b"enum(Windows.Security.Credentials.UI.UserConsentVerificationResult;i4)",
    );
    const NAME: windows_core::imp::ConstBuffer = windows_core::imp::ConstBuffer::from_slice(
        b"Windows.Security.Credentials.UI.UserConsentVerificationResult",
    );
}
pub struct UserConsentVerifier;
impl UserConsentVerifier {
    pub fn CheckAvailabilityAsync()
    -> windows_core::Result<windows_future::IAsyncOperation<UserConsentVerifierAvailability>> {
        Self::IUserConsentVerifierStatics(|this| unsafe {
            let mut result__ = core::mem::zeroed();
            (windows_core::Interface::vtable(this).CheckAvailabilityAsync)(
                windows_core::Interface::as_raw(this),
                &mut result__,
            )
            .and_then(|| windows_core::imp::from_abi(result__))
        })
    }
    fn IUserConsentVerifierStatics<
        R,
        F: FnOnce(&IUserConsentVerifierStatics) -> windows_core::Result<R>,
    >(
        callback: F,
    ) -> windows_core::Result<R> {
        static SHARED: windows_core::imp::FactoryCache<
            UserConsentVerifier,
            IUserConsentVerifierStatics,
        > = windows_core::imp::FactoryCache::new();
        SHARED.call(callback)
    }
}
impl windows_core::RuntimeName for UserConsentVerifier {
    const NAME: &'static str = "Windows.Security.Credentials.UI.UserConsentVerifier";
}
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UserConsentVerifierAvailability(pub i32);
impl UserConsentVerifierAvailability {
    pub const Available: Self = Self(0);
    pub const DeviceNotPresent: Self = Self(1);
    pub const NotConfiguredForUser: Self = Self(2);
    pub const DisabledByPolicy: Self = Self(3);
    pub const DeviceBusy: Self = Self(4);
}
impl windows_core::imp::TypeKind for UserConsentVerifierAvailability {
    type TypeKind = windows_core::imp::CopyType;
}
impl windows_core::RuntimeType for UserConsentVerifierAvailability {
    const SIGNATURE: windows_core::imp::ConstBuffer = windows_core::imp::ConstBuffer::from_slice(
        b"enum(Windows.Security.Credentials.UI.UserConsentVerifierAvailability;i4)",
    );
    const NAME: windows_core::imp::ConstBuffer = windows_core::imp::ConstBuffer::from_slice(
        b"Windows.Security.Credentials.UI.UserConsentVerifierAvailability",
    );
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WindowId {
    pub value: u64,
}
impl windows_core::imp::TypeKind for WindowId {
    type TypeKind = windows_core::imp::CopyType;
}
impl windows_core::RuntimeType for WindowId {
    const SIGNATURE: windows_core::imp::ConstBuffer =
        windows_core::imp::ConstBuffer::from_slice(b"struct(Windows.UI.WindowId;u8)");
    const NAME: windows_core::imp::ConstBuffer =
        windows_core::imp::ConstBuffer::from_slice(b"Windows.UI.WindowId");
}
