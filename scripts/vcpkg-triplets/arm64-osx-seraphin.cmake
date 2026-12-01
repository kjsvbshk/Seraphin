# BORRADOR SIN PROBAR: ver plan Fase 9, macOS aplazado (lo usan los borradores de scripts/mac/).
# macOS Apple Silicon, bibliotecas DINAMICAS: solo para libheif + libde265 (LGPL, dylib aparte que el
# usuario puede sustituir). scripts/mac/fetch-libheif.sh les graba despues `@loader_path`.
# - Minimo macOS 13 (el de la app).
# - Solo Release: la app no usa las variantes de depuracion.
# - `-headerpad_max_install_names`: deja hueco en las cabeceras Mach-O para que install_name_tool
#   pueda cambiar los nombres de instalacion a `@loader_path/...` sin quedarse sin espacio.
set(VCPKG_TARGET_ARCHITECTURE arm64)
set(VCPKG_CRT_LINKAGE dynamic)
set(VCPKG_LIBRARY_LINKAGE dynamic)
set(VCPKG_CMAKE_SYSTEM_NAME Darwin)
set(VCPKG_OSX_ARCHITECTURES arm64)
set(VCPKG_OSX_DEPLOYMENT_TARGET 13.0)
set(VCPKG_BUILD_TYPE release)
set(VCPKG_LINKER_FLAGS "-Wl,-headerpad_max_install_names")
