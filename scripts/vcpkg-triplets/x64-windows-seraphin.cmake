# DLL dinamicas con CRT estatica: heif.dll y libde265.dll no importan VCRUNTIME140/MSVCP140/api-ms-win-crt-*,
# asi que la app no necesita el VC++ Redistributable.
set(VCPKG_TARGET_ARCHITECTURE x64)
set(VCPKG_CRT_LINKAGE static)
set(VCPKG_LIBRARY_LINKAGE dynamic)
