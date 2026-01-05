/*
 * Copyright (C) 2025 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

use crate::{
    sys,
    sys::{
        trusty_peer_id, trusty_peer_id_kind_t, trusty_peer_id_storage, TRUSTY_PEER_ID_KIND_INVALID,
    },
};
use zerocopy::{FromZeros, IntoBytes};

/// Reference to a generic `trusty_peer_id` whose size is known at runtime.
///
/// TODO: We'd really like to use Bindgen's [`flexarray-dst`][dst] option to so that we could use
/// `&trusty_peer_id<[u8]>` instead of defining a custom reference type, but that requires the
/// unstable and experimental features `ptr_metadata` and `layout_for_ptr`.
///
/// [dst]: https://rust-lang.github.io/rust-bindgen/using-fam.html#using-dynamically-sized-types
#[derive(Clone, Copy)]
pub struct TrustyPeerIdRef<'a> {
    header: &'a trusty_peer_id,
    len: usize,
}

/// A wrapper around `trusty_peer_id_storage` which keeps track of the size of the generic
/// `trusty_peer_id` it holds.
pub struct TrustyPeerIdStorageSized {
    inner: trusty_peer_id_storage,
    /// Not using `usize` because:
    ///   1. `accept2` syscall takes a `*mut u32` argument, with which it expects to be able to
    ///      a. read the size of the peer ID buffer passed in, and to
    ///      b. write the size of the peer ID written to that buffer.
    ///   2. `len` will always be smaller than `size_of::<trusty_peer_id_storage>()`, which should
    ///      easily fit inside `u32`.
    len: u32,
}

/// Trait that marks a type as a kind of `trusty_peer_id`. Provides info to convert back and forth
/// between this type and the generic, dynamically-sized `trusty_peer_id`.
///
/// # Safety
///
/// Implementing `TrustyPeerId` for a type `T` promises that:
///   1. Prefix - `trusty_peer_id` is a prefix of `T`, e.g. because `T` is `repr(C)` and its initial
///      members are the same type and order as `trusty_peer_id`'s.
///   2. No Padding - `T`'s size is equal to the sum of the sizes of its members, i.e. `T` has no
///      compiler-added padding.
///   3. len Impl - `T::len(data)` is runtime size of a `T`, where `data` is a pointer to the byte
///      directly after that `T`'s `trusty_peer_id` prefix.
///   4. Distinct KIND - The value of `T::KIND` is distinct from `U::KIND` for all other
///      `U: TrustyPeerId`.
///   5. KIND Range - The value of `T::KIND` is less than TRUSTY_PEER_FIRST_USERSPACE_AVAILABLE_KIND
///      if `T` is a kernel-defined type, and greater than or equal to
///      TRUSTY_PEER_FIRST_USERSPACE_AVAILABLE_KIND if `T` is a userspace-defined type.
pub unsafe trait TrustyPeerId {
    /// The discriminant value used for the `trusty_peer_id::kind` field for instances of type `T`.
    ///
    /// # Safety
    ///
    /// * Must be distinct from `U::KIND` for all other `U: TrustyPeerId`.
    /// * Must be less than TRUSTY_PEER_FIRST_USERSPACE_AVAILABLE_KIND if `T` is a  kernel-defined
    ///   type, and greater than or equal to TRUSTY_PEER_FIRST_USERSPACE_AVAILABLE_KIND if `T` is a
    ///   userspace-defined type.
    const KIND: trusty_peer_id_kind_t;

    /// Calculates the runtime length of a `trusty_peer_id` with concrete type `T`.
    ///
    /// # Safety
    ///
    /// Must only be called on a pointer to the byte directly after the end of `T`'s
    /// `trusty_peer_id` prefix. The whole rest of `T` (i.e. `trusty_peer_id::data`) must be
    /// accessible through that pointer.
    ///
    /// For example:
    /// ```
    /// let t: T = ...;
    /// let id: trusty_peer_id = unsafe { &*core::ptr::from_ref(t).cast() };
    /// // Safe because id.data points into T, right after the prefix T shares with trusty_peer_id.
    /// let len = unsafe { T::len(id.data.as_ptr()) };
    /// assert_eq!(len, core::mem::size_of_val(&t));
    /// ```
    unsafe fn len(data: *const u8) -> usize;
}

/// Extension trait to provide convenience methods for implementors of `TrustyPeerId`.
pub trait TrustyPeerIdExt {
    /// Converts a reference to this concrete peer ID type into `TrustyPeerIdRef`, i.e. a fat
    /// pointer to the generic `trusty_peer_id`.
    fn as_generic(&self) -> TrustyPeerIdRef<'_>;

    /// Converts a reference to this concrete peer ID type into a reference to its raw bytes.
    fn as_bytes(&self) -> &[u8];
}

/// Error enum for [`TrustyPeerIdRef::try_as_concrete`]
#[derive(Debug)]
pub enum AsConcreteError {
    /// The `trusty_peer_id`'s kind didn't match the kind of the concrete type we're casting to.
    KindMismatch {
        actual: trusty_peer_id_kind_t,
        expected: trusty_peer_id_kind_t,
        ty_name: &'static str,
    },
    /// The `trusty_peer_id`'s length didn't match what the concrete type expected.
    LengthMismatch {
        actual: usize,
        expected: usize,
        ty_name: &'static str,
        kind: trusty_peer_id_kind_t,
    },
}

impl<'a> TrustyPeerIdRef<'a> {
    /// Constructs a `TrustyPeerIdRef` from a `trusty_peer_id` and the length of its
    /// `trusty_peer_id::data`.
    ///
    /// # Safety
    ///
    /// `len` must be the correct runtime size of `*id`.
    pub unsafe fn from_raw_parts(id: &'a trusty_peer_id, len: usize) -> Self {
        assert!(len >= core::mem::size_of::<trusty_peer_id>());
        Self { header: id, len }
    }

    /// Breaks a `TrustyPeerIdRef` into a `&trusty_peer_id` and the length of its
    /// `trusty_peer_id::data`.
    ///
    /// Most common use case is so that it can be passed to a C-abi function and reconstructed (with
    /// [`Self::from_raw_parts`]) on the other side.
    pub fn into_raw_parts(self) -> (&'a trusty_peer_id, usize) {
        (self.header, self.len)
    }

    /// Casts a generic `trusty_peer_id` into the concrete type specified by its
    /// `trusty_peer_id::kind`.
    ///
    /// # Panics
    ///
    /// Panics if:
    ///   * `self.kind()` doesn't match `T::KIND`
    ///   * `self.len` doesn't match the value `T::len` reports for this peer ID.
    pub fn as_concrete<T: TrustyPeerId>(self) -> &'a T {
        self.try_as_concrete::<T>().expect("Conversion failure due to programmer error.")
    }

    /// Tries to cast a generic `trusty_peer_id` into the concrete type specified by its
    /// `trusty_peer_id::kind`.
    pub fn try_as_concrete<T: TrustyPeerId>(self) -> Result<&'a T, AsConcreteError> {
        if self.header.kind != T::KIND {
            return Err(AsConcreteError::KindMismatch {
                actual: self.header.kind,
                expected: T::KIND,
                ty_name: core::any::type_name::<T>(),
            });
        }

        // Need to cast `c_char` to `u8` on targets where they're not the same.
        let data = self.header.data.as_ptr().cast();
        // Safety:
        //   `self.header.data.as_ptr()` points into the internals of a `T`, directly after the end
        //   of the sized portion of `self.header`.
        //   We know the type `T` is correct because the kind matches.
        let len = unsafe { T::len(data) };
        assert!(self.len >= len);

        if self.len != len {
            return Err(AsConcreteError::LengthMismatch {
                actual: self.len,
                expected: len,
                ty_name: core::any::type_name::<T>(),
                kind: T::KIND,
            });
        }

        let p = core::ptr::from_ref(self.header).cast();
        // Safety:
        //   It's valid to reinterpret `&trusty_peer_id` as `&T` because the matching kind means
        //   that the `trusty_peer_id` `self` is pointing to is actually a `T`.
        Ok(unsafe { &*p })
    }

    /// Get this ID's `trusty_peer_id::kind`.
    pub fn kind(self) -> trusty_peer_id_kind_t {
        self.header.kind
    }

    /// Get this ID's `trusty_peer_id::data`.
    pub fn data(self) -> &'a [u8] {
        let data_len = self.len - core::mem::size_of::<trusty_peer_id>();
        // Safety:
        //   Constructing this type promised that `self.len` is the correct length for the whole
        //   `trusty_peer_id` that `self.header` begins, so `self.header.data` must be the entire
        //   remaining length.
        //
        // Need to use `as_bytes` to cast on targets where `c_char` is not `u8`.
        unsafe { self.header.data.as_slice(data_len) }.as_bytes()
    }

    /// Get this `trusty_peer_id` as a slice of raw bytes.
    pub fn as_bytes(self) -> &'a [u8] {
        // Safety:
        //   The slice length is the same as the size of the whole `trusty_peer_id` object because
        //   `TrustyPeerIdRef`'s constructors ensure `self.len` is the `trusty_peer_id`'s runtime
        //   size. The C headers promise that none of the `trusty_peer_id` types have padding, so
        //   all bytes within that slice are initialized. All initialized bitpatterns are valid for
        //   `u8`, so it's valid to interpret any of the `trusty_peer_id`'s bytes as `u8.`
        unsafe { core::slice::from_raw_parts(core::ptr::from_ref(self.header).cast(), self.len) }
    }
}

impl TrustyPeerIdStorageSized {
    const MAX_LEN: u32 = core::mem::size_of::<trusty_peer_id_storage>() as u32;

    /// Create a new `trusty_peer_id` owned storage, ready to be written to.
    ///
    /// The storage will contain an invalid peer ID, and the size will be the size of the largest
    /// peer ID this storage can fit.
    ///
    /// Trying to use the contained, invalid peer ID will result in an error; the intended use of
    /// this function to overwrite it immediately:
    ///
    /// ```
    /// let id = TrustyPeerIdStorageSized::invalid();
    /// let (id_ptr, len_ptr) = id.as_ptrs();
    /// let rc = unsafe { accept2(handle, id_ptr, len_ptr) };
    /// assert!(rc >= 0);
    /// let id = id.as_generic();
    /// ```
    pub fn invalid() -> Self {
        Self {
            inner: trusty_peer_id_storage {
                kind: TRUSTY_PEER_ID_KIND_INVALID,
                data: FromZeros::new_zeroed(),
            },
            len: Self::MAX_LEN,
        }
    }

    /// Copy the referent of a generic `trusty_peer_id` into owned storage.
    ///
    /// # Panics
    ///
    /// Panics if the generic `id`'s length is longer than will fit in a `trusty_peer_id_storage`.
    /// This should only happen during development; `trusty_peer_id_storage` should always be kept
    /// large enough to fit any ID type that it may be used with.
    pub fn from_generic(id: TrustyPeerIdRef<'_>) -> Self {
        assert!(
            id.len
                <= Self::MAX_LEN
                    .try_into()
                    .expect("usize is wider or equal to u32 on our platforms."),
            "Generic id (kind: {}) too long. Has {} bytes but trusty_peer_id_storage only fits {}.",
            id.kind(),
            id.len,
            Self::MAX_LEN
        );

        let data = id.data();
        let mut result = Self {
            inner: trusty_peer_id_storage { kind: id.kind(), data: FromZeros::new_zeroed() },
            len: id.len.try_into().expect("Just checked that len <= Self::MAX_LEN, which is u32."),
        };
        result.inner.data.as_mut_bytes()[..data.len()].copy_from_slice(data);
        result
    }

    /// Copy a concrete ID into owned generic storage.
    ///
    /// # Panics
    ///
    /// Panics if `size_of<T>()` is greater than will fit in a `trusty_peer_id_storage`. This should
    /// only happen during development; `trusty_peer_id_storage` should always be kept large enough
    /// to fit any ID type that it may be used with.
    pub fn from_concrete<T: TrustyPeerId>(id: &T) -> Self {
        Self::from_generic(id.as_generic())
    }

    /// Constructs a generic ID from a reference to a byte slice containing a serialized ID.
    ///
    /// # Panics
    ///
    /// Panics if `bytes` is too small to fit a `trusty_peer_id` or too bit to fit in a
    /// `trusty_peer_id_storage`.
    pub fn read_from_bytes(bytes: &[u8]) -> Self {
        assert!(
            bytes.len() >= core::mem::size_of::<trusty_peer_id>(),
            "bytes isn't big enough (len: {}) to contain a trusty_peer_id",
            bytes.len()
        );
        assert!(
            bytes.len() <= core::mem::size_of::<trusty_peer_id_storage>(),
            "bytes is too big (len: {}) to fit in a trusty_peer_id_storage",
            bytes.len()
        );

        let mut result = Self {
            inner: zerocopy::FromZeros::new_zeroed(),
            len: bytes
                .len()
                .try_into()
                .expect("Just checked that len <= Self::MAX_LEN, which is u32."),
        };
        result.inner.as_mut_bytes()[..bytes.len()].copy_from_slice(bytes);
        result
    }

    /// Gets pointers to the internals of this `TrustyPeerIdStorageSized`.
    ///
    /// Callers are responsible for upholding `TrustyPeerIdStorageSized` invariants, which are that
    /// for `let (id_ptr, len_ptr) = id.as_ptrs()`
    ///   1. `*id_ptr` must be a `trusty_peer_id` with dynamic size less than or equal to the size
    ///      of `trusty_peer_id_storage`, and that
    ///   2. `*len_ptr` must be the dynamic size of `*id_ptr`.
    pub fn as_ptrs(&mut self) -> (*mut trusty_peer_id, *mut u32) {
        (core::ptr::from_mut(&mut self.inner).cast(), core::ptr::from_mut(&mut self.len))
    }

    /// Get a generic reference to the stored ID.
    pub fn as_generic(&self) -> TrustyPeerIdRef<'_> {
        let p = core::ptr::from_ref(&self.inner).cast();
        // Safety:
        //   It's valid reinterpret `&trusty_peer_id_storage` as`&trusty_peer_id` because
        //   `trusty_peer_id_storage` is guaranteed to have `trusty_peer_id` as a prefix. All other
        //   pointer deref invariants hold because we constructed this pointer from a shared
        //   reference with the same lifetime  as what we're returning.
        let header = unsafe { &*p };
        let len = self.len.try_into().expect("usize is wider or equal to u32 on our platforms.");

        // Safety:
        //   `TrustyPeerIdStorageSized` is always constructed with a self.len that accurately
        //   describes the runtime size of `self.inner`.
        unsafe { TrustyPeerIdRef::from_raw_parts(header, len) }
    }

    /// Trys to get a reference to the stored ID and cast it to the concrete type `T`.
    pub fn try_as_concrete<T: TrustyPeerId>(&self) -> Result<&T, AsConcreteError> {
        self.as_generic().try_as_concrete::<T>()
    }

    /// Get a reference to the stored ID and cast it to the concrete type `T`.
    ///
    /// # Panics
    ///
    /// Panics if:
    ///   * `self.kind()` doesn't match `T::KIND`
    ///   * `self.len` doesn't match the value `T::len` reports for this peer ID.
    pub fn as_concrete<T: TrustyPeerId>(&self) -> &T {
        self.as_generic().as_concrete::<T>()
    }
}

impl<T: TrustyPeerId> TrustyPeerIdExt for T {
    fn as_generic(&self) -> TrustyPeerIdRef<'_> {
        let p = core::ptr::from_ref(self).cast();
        // Safety:
        //   It's valid reinterpret `&Self` as `&trusty_peer_id` because by implementing
        //   `TrustyPeerId`, `T` promises that it has `trusty_peer_id` as a prefix. All other
        //   pointer deref invariants hold because we constructed this pointer from a shared
        //   reference with the same lifetime  as what we're returning.
        let header: &trusty_peer_id = unsafe { &*p };

        // Need to cast `c_char` to `u8` on targets where they're not the same.
        let data = header.data.as_ptr().cast();
        // Safety:
        //   `data` points into the internals of a `T`, directly after the end of `header`.
        //   We know the type `T` is correct because the kind matches.
        let len = unsafe { T::len(data) };

        // Safety:
        //   <T as TrustyPeerId>::len promises to return the correct runtime size of `header`, so we
        //   can depend on it being correct here.
        unsafe { TrustyPeerIdRef::from_raw_parts(header, len) }
    }

    fn as_bytes(&self) -> &[u8] {
        self.as_generic().as_bytes()
    }
}

impl core::fmt::Display for AsConcreteError {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Self::KindMismatch { actual, expected, ty_name } => {
                write!(f, "Kind must match {ty_name}::KIND ({expected}) to convert; found {actual}")
            }
            Self::LengthMismatch { actual, expected, ty_name, kind } => write!(
                f,
                "Length mismatch for peer ID kind {kind} ({ty_name}). Found {actual}, expected \
                    {expected}. Are kernel and userspace using different versions?"
            ),
        }
    }
}

impl sys::trusty_peer_id_uuid {
    pub fn new(id: sys::uuid) -> Self {
        Self { kind: sys::TRUSTY_PEER_ID_KIND_UUID, id }
    }
}
impl sys::trusty_peer_id_uuid_sized {
    pub fn new(id: sys::uuid) -> Self {
        Self {
            size: core::mem::size_of::<sys::trusty_peer_id_uuid>()
                .try_into()
                .expect("Size of trusty_peer_id_uuid is smaller than u64::MAX"),
            peer_id: sys::trusty_peer_id_uuid::new(id),
        }
    }
}

impl sys::trusty_peer_id_vmid_ffa {
    pub fn new(id: u16) -> Self {
        Self {
            kind: sys::TRUSTY_PEER_ID_KIND_VMID_FFA,
            reserved_1: 1, // Mandated by doccomment in trusty_peer_id.h
            id,
            padding: FromZeros::new_zeroed(),
        }
    }
}
impl sys::trusty_peer_id_vmid_ffa_sized {
    pub fn new(id: u16) -> Self {
        Self {
            size: core::mem::size_of::<sys::trusty_peer_id_vmid_ffa>()
                .try_into()
                .expect("Size of trusty_peer_id_vmid_ffa is smaller than u64::MAX"),
            peer_id: sys::trusty_peer_id_vmid_ffa::new(id),
        }
    }
}
