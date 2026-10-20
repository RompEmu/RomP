CARGO_VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
VERSION ?= $(CARGO_VERSION)
RELEASE := $(VERSION:v%=%)
ARCH := $(shell uname -m)

DIST := dist
BIN := target/release
BUNDLE_ID := io.github.rompemu.romp
ICON := crates/romp-app/assets/icon-macos.png
LIBUSB := 1.0.30
LIBUSB_SHA256 := fea36f34f9156400209595e300840767ab1a385ede1dc7ee893015aea9c6dbaf
LIBUSB_SRC := target/libusb-$(LIBUSB)
LIBUSB_DYLIB := $(LIBUSB_SRC)/libusb/.libs/libusb-1.0.0.dylib
MOLTENVK := 1.4.1
MOLTENVK_SHA256 := 5ea0c259df7ded9a275444820f09cced54d6e5a7c7a31d262de62a5cdb7e15cf
MOLTENVK_TAR := target/MoltenVK-$(MOLTENVK)-macos.tar
APPIMAGETOOL_VERSION := 1.9.1
APPIMAGETOOL_SHA256 := ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
APPIMAGETOOL := target/appimagetool-$(APPIMAGETOOL_VERSION)-x86_64.AppImage
# appimagetool otherwise embeds the runtime from type2-runtime's moving "continuous" release.
APPIMAGE_RUNTIME_VERSION := 20251108
APPIMAGE_RUNTIME_SHA256 := 2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
APPIMAGE_RUNTIME := target/appimage-runtime-$(APPIMAGE_RUNTIME_VERSION)-x86_64
NFPM_VERSION := 2.47.0
NFPM_SHA256 := 0660ca602b2d2d2ae4781a06c692b3eeb9d437ffea05b831d76e41f4a3188783
NFPM := target/nfpm-$(NFPM_VERSION)

APP := $(DIST)/RomP.app
ICONSET := $(DIST)/RomP.iconset
MACOS_ZIP := $(DIST)/RomP-$(RELEASE)-macos-$(ARCH).zip
LINUX_NAME := RomP-$(RELEASE)-linux-$(ARCH)
LINUX_TAR := $(DIST)/$(LINUX_NAME).tar.gz
APPDIR := $(DIST)/RomP.AppDir
APPIMAGE := $(DIST)/RomP-$(RELEASE)-$(ARCH).AppImage
# For AppImageUpdate and the like: nightlies follow the nightly release, releases the latest one.
APPIMAGE_CHANNEL := $(if $(filter nightly,$(RELEASE)),nightly,latest)
APPIMAGE_UPDATE := gh-releases-zsync|RompEmu|RomP|$(APPIMAGE_CHANNEL)|RomP-*-$(ARCH).AppImage.zsync
# winit loads these when it starts on X11 and panics without them, and minimal installs
# don't have libxkbcommon-x11, so the AppImage brings them. None is on AppImage's excludelist.
LINUX_LIBDIR := /usr/lib/x86_64-linux-gnu
APPIMAGE_LIBS := libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1
APPIMAGE_LIB_PACKAGES := libxkbcommon0 libxkbcommon-x11-0 libxcb-xkb1
PACKAGE := $(DIST)/RomP-$(RELEASE)-$(ARCH)
WINDOWS_NAME := RomP-$(RELEASE)-windows-$(ARCH)
WINDOWS_ZIP := $(DIST)/$(WINDOWS_NAME).zip

ifeq ($(OS),Windows_NT)
PLATFORM := windows
else ifeq ($(shell uname -s),Darwin)
PLATFORM := macos
else
PLATFORM := linux
endif

ifeq ($(PLATFORM),macos)
SHA512 := shasum -a 512
else
SHA512 := sha512sum
endif

define checksum
cd $(DIST) && $(SHA512) $(notdir $(1)) > $(notdir $(1)).sha512
endef

define zip_app
rm -f $(MACOS_ZIP)
ditto -c -k --keepParent $(APP) $(MACOS_ZIP)
$(call checksum,$(MACOS_ZIP))
endef

.PHONY: build app appimage packages glibc-check dist dist-macos dist-linux dist-windows clean
.PHONY: check file-sizes fmt-check clippy test deny typos workflows translation-tools translations translations-check pseudo release-notes update-rcheevos

build:
	cargo build --release --locked

$(MOLTENVK_TAR):
	mkdir -p $(dir $@)
	curl -fsSL -o $@.tmp https://github.com/KhronosGroup/MoltenVK/releases/download/v$(MOLTENVK)/MoltenVK-macos.tar
	echo "$(MOLTENVK_SHA256)  $@.tmp" | shasum -a 256 -c -
	mv $@.tmp $@

$(APPIMAGETOOL):
	mkdir -p $(dir $@)
	curl -fsSL -o $@.tmp https://github.com/AppImage/appimagetool/releases/download/$(APPIMAGETOOL_VERSION)/appimagetool-x86_64.AppImage
	echo "$(APPIMAGETOOL_SHA256)  $@.tmp" | sha256sum -c -
	chmod +x $@.tmp
	mv $@.tmp $@

$(APPIMAGE_RUNTIME):
	mkdir -p $(dir $@)
	curl -fsSL -o $@.tmp https://github.com/AppImage/type2-runtime/releases/download/$(APPIMAGE_RUNTIME_VERSION)/runtime-x86_64
	echo "$(APPIMAGE_RUNTIME_SHA256)  $@.tmp" | sha256sum -c -
	mv $@.tmp $@

$(NFPM):
	mkdir -p $(dir $@)
	curl -fsSL -o $@.tar.gz https://github.com/goreleaser/nfpm/releases/download/v$(NFPM_VERSION)/nfpm_$(NFPM_VERSION)_Linux_x86_64.tar.gz
	echo "$(NFPM_SHA256)  $@.tar.gz" | sha256sum -c -
	tar -xzOf $@.tar.gz nfpm > $@.tmp
	rm $@.tar.gz
	chmod +x $@.tmp
	mv $@.tmp $@

$(LIBUSB_SRC).tar.bz2:
	mkdir -p target
	curl -fsSL -o $@.tmp https://github.com/libusb/libusb/releases/download/v$(LIBUSB)/libusb-$(LIBUSB).tar.bz2
	echo "$(LIBUSB_SHA256)  $@.tmp" | shasum -a 256 -c -
	mv $@.tmp $@

$(LIBUSB_DYLIB): $(LIBUSB_SRC).tar.bz2
	tar -xjf $< -C target
	cd $(LIBUSB_SRC) && lt_cv_sys_max_cmd_len=131072 ./configure --disable-static
	$(MAKE) -C $(LIBUSB_SRC)/libusb

# Cargo runners and the app both look for dylibs in @executable_path/../Frameworks.
ifeq ($(PLATFORM)-$(ARCH),macos-arm64)
build: macos-frameworks
endif

MACOS_FRAMEWORKS := target/Frameworks/libMoltenVK.dylib target/Frameworks/libusb-1.0.0.dylib
.PHONY: macos-frameworks
macos-frameworks: $(MACOS_FRAMEWORKS)

target/Frameworks/libMoltenVK.dylib: $(MOLTENVK_TAR)
	mkdir -p $(@D)
	tar -xOf $< MoltenVK/MoltenVK/dynamic/dylib/macOS/libMoltenVK.dylib > $@.tmp
	lipo -thin arm64 -output $@.tmp $@.tmp
	codesign --force --sign - $@.tmp
	mv $@.tmp $@

target/Frameworks/libusb-1.0.0.dylib: $(LIBUSB_DYLIB)
	mkdir -p $(@D)
	cp $< $@.tmp
	codesign --force --sign - $@.tmp
	mv $@.tmp $@

# The signed app signs every nested library with the same Developer ID.
USB_SIGN = codesign --force --sign -
signed-app: USB_SIGN = $(CODESIGN)
app: build macos-frameworks
	rm -rf $(APP) $(ICONSET)
	mkdir -p $(APP)/Contents/MacOS $(APP)/Contents/Frameworks $(APP)/Contents/Resources $(ICONSET)
	cp $(BIN)/romp $(BIN)/romp-runner $(APP)/Contents/MacOS/
	cp $(MACOS_FRAMEWORKS) $(APP)/Contents/Frameworks/
	cp $(LIBUSB_SRC)/COPYING $(APP)/Contents/Resources/libusb-LICENSE
	cp $(LIBUSB_SRC).tar.bz2 $(APP)/Contents/Resources/
	cp LICENSE $(APP)/Contents/Resources/
	cp -R crates/romp-app/shaders $(APP)/Contents/Resources/
	tar -xOf $(MOLTENVK_TAR) MoltenVK/LICENSE > $(APP)/Contents/Resources/MoltenVK-LICENSE
	sed -e 's/@VERSION@/$(CARGO_VERSION)/g' -e 's/@BUNDLE_ID@/$(BUNDLE_ID)/g' \
		packaging/macos/Info.plist > $(APP)/Contents/Info.plist
	for size in 16 32 128 256 512; do \
		sips -z $$size $$size $(ICON) --out $(ICONSET)/icon_$${size}x$${size}.png >/dev/null && \
		sips -z $$((size * 2)) $$((size * 2)) $(ICON) --out $(ICONSET)/icon_$${size}x$${size}@2x.png >/dev/null || exit 1; \
	done
	iconutil --convert icns --output $(APP)/Contents/Resources/RomP.icns $(ICONSET)
	rm -rf $(ICONSET)
	$(USB_SIGN) $(APP)/Contents/Frameworks/libusb-1.0.0.dylib
	codesign --force --sign - $(APP)/Contents/Frameworks/libMoltenVK.dylib
	codesign --force --sign - $(APP)/Contents/MacOS/romp-runner
	codesign --force --sign - $(APP)

dist: dist-$(PLATFORM)

dist-macos: app
	$(zip_app)

appimage: build $(APPIMAGETOOL) $(APPIMAGE_RUNTIME)
	rm -rf $(APPDIR) $(APPIMAGE)
	mkdir -p $(APPDIR)/usr/bin $(APPDIR)/usr/lib $(APPDIR)/usr/share/applications $(APPDIR)/usr/share/metainfo $(APPDIR)/usr/share/icons/hicolor/256x256/apps
	cp $(BIN)/romp $(BIN)/romp-runner $(APPDIR)/usr/bin/
	cp -R crates/romp-app/shaders $(APPDIR)/usr/bin/
	cp packaging/linux/romp.desktop $(APPDIR)/
	cp packaging/linux/romp.desktop $(APPDIR)/usr/share/applications/
	cp packaging/linux/$(BUNDLE_ID).metainfo.xml $(APPDIR)/usr/share/metainfo/
	appstreamcli validate --no-net $(APPDIR)/usr/share/metainfo/$(BUNDLE_ID).metainfo.xml
	cp packaging/linux/romp.png $(APPDIR)/
	cp packaging/linux/romp.png $(APPDIR)/usr/share/icons/hicolor/256x256/apps/
	cp -L $(addprefix $(LINUX_LIBDIR)/,$(APPIMAGE_LIBS)) $(APPDIR)/usr/lib/
	patchelf --set-rpath '$$ORIGIN/../lib' $(APPDIR)/usr/bin/romp
	patchelf --set-rpath '$$ORIGIN' $(addprefix $(APPDIR)/usr/lib/,$(APPIMAGE_LIBS))
	for pkg in $(APPIMAGE_LIB_PACKAGES); do \
		mkdir -p $(APPDIR)/usr/share/doc/$$pkg && cp /usr/share/doc/$$pkg/copyright $(APPDIR)/usr/share/doc/$$pkg/ || exit 1; \
	done
	ln -s usr/bin/romp $(APPDIR)/AppRun
# zsyncmake writes the .zsync file to the current folder.
	cd $(DIST) && ARCH=$(ARCH) $(abspath $(APPIMAGETOOL)) --runtime-file $(abspath $(APPIMAGE_RUNTIME)) \
		--updateinformation '$(APPIMAGE_UPDATE)' $(notdir $(APPDIR)) $(notdir $(APPIMAGE))
	test -f $(APPIMAGE).zsync
	rm -rf $(APPDIR)
	$(call checksum,$(APPIMAGE))

packages: build $(NFPM)
	for packager in deb rpm; do \
		ROMP_VERSION=$(CARGO_VERSION) $(NFPM) package --config packaging/linux/nfpm.yaml \
			--packager $$packager --target $(PACKAGE).$$packager || exit 1; \
		(cd $(DIST) && $(SHA512) $(notdir $(PACKAGE)).$$packager > $(notdir $(PACKAGE)).$$packager.sha512) || exit 1; \
	done

# The oldest supported Ubuntu LTS has this one; a newer requirement wouldn't start there.
GLIBC_MAX := 2.35

glibc-check:
	@for bin in $(BIN)/romp $(BIN)/romp-runner; do \
		need=$$(objdump -T $$bin | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -V | tail -n 1); \
		echo "$$bin needs glibc $$need"; \
		[ "$$(printf '%s\n' $$need $(GLIBC_MAX) | sort -V | tail -n 1)" = "$(GLIBC_MAX)" ] || { echo "that's newer than $(GLIBC_MAX)"; exit 1; }; \
	done

dist-linux: appimage packages
	rm -rf $(DIST)/$(LINUX_NAME) $(LINUX_TAR)
	mkdir -p $(DIST)/$(LINUX_NAME)
	cp $(BIN)/romp $(BIN)/romp-runner README.md LICENSE $(DIST)/$(LINUX_NAME)/
	cp -R crates/romp-app/shaders $(DIST)/$(LINUX_NAME)/
	tar -czf $(LINUX_TAR) -C $(DIST) $(LINUX_NAME)
	rm -rf $(DIST)/$(LINUX_NAME)
	$(call checksum,$(LINUX_TAR))

dist-windows: build
	rm -rf $(DIST)/$(WINDOWS_NAME) $(WINDOWS_ZIP)
	mkdir -p $(DIST)/$(WINDOWS_NAME)
	cp $(BIN)/romp.exe $(BIN)/romp-runner.exe README.md LICENSE $(DIST)/$(WINDOWS_NAME)/
	cp -R crates/romp-app/shaders $(DIST)/$(WINDOWS_NAME)/
	cd $(DIST) && 7z a -bso0 $(WINDOWS_NAME).zip $(WINDOWS_NAME)
	rm -rf $(DIST)/$(WINDOWS_NAME)
	$(call checksum,$(WINDOWS_ZIP))

clean:
	rm -rf $(DIST)

check: file-sizes fmt-check clippy test deny typos workflows translations-check

file-sizes: SHELL := bash
file-sizes:
	@set -o pipefail; git ls-files --format='%(objectsize) %(path)' | \
		awk '$$1 > 5 * 1024 * 1024 { print "File exceeds 5 MiB (bytes and path): " $$0; failed = 1 } END { exit failed }'

TRANSLATIONS := crates/romp-app/translations
SLINT_TR := slint-tr-extractor@1.18.1
XTR := xtr@0.1.11

# Line numbers and dates would change the templates whenever code moves.
define tidy_pot
	awk '/^"POT-Creation-Date:/ { next } \
		/^#: / { n = split($$0, refs, " "); out = "#:"; split("", seen); \
			for (i = 2; i <= n; i++) { sub(/:[0-9]+$$/, "", refs[i]); if (!seen[refs[i]]++) out = out " " refs[i] } \
			print out; next } \
		{ print }' $(1) > $(1).tmp && mv $(1).tmp $(1)
endef

translation-tools:
	@command -v slint-tr-extractor > /dev/null || cargo install --locked $(SLINT_TR)
	@command -v xtr > /dev/null || cargo install --locked $(XTR)

translations: translation-tools
	slint-tr-extractor --no-default-translation-context -d romp-app -o $(TRANSLATIONS)/romp-app.pot crates/romp-app/ui/*.slint crates/romp-app/ui/big_picture/*.slint
	$(call tidy_pot,$(TRANSLATIONS)/romp-app.pot)
	# xtr follows modules from main.rs but misses one of two modules with the same name.
	xtr --add-location file -o $(TRANSLATIONS)/rust.pot $$(find crates/romp-app/src -name '*.rs' | sort)
	$(call tidy_pot,$(TRANSLATIONS)/rust.pot)

pseudo: translations
	python3 $(TRANSLATIONS)/pseudo.py $(TRANSLATIONS)

translations-check: translations
	git diff --exit-code -- $(TRANSLATIONS)/*.pot

fmt-check:
	cargo fmt --all --check

clippy:
	CARGO_INCREMENTAL=0 cargo clippy --workspace --all-targets --locked --config 'build.warnings="deny"' -- -D warnings

test:
	CARGO_INCREMENTAL=0 cargo test --workspace --locked

deny:
	cargo deny check -D advisory-not-detected

typos:
	typos

workflows:
	actionlint
	zizmor .github

release-notes:
	@awk -v heading="## [$(VERSION)]" ' \
		index($$0, "## [") == 1 { if (found) exit; found = index($$0, heading) == 1; next } \
		found && (printed || NF) { print; printed = 1 } \
		END { if (!printed) { print "No changelog entry for $(VERSION)" > "/dev/stderr"; exit 1 } }' CHANGELOG.md

RCHEEVOS_DIR := crates/romp-cheevos/rcheevos
# Only RAIntegration on Windows and external clients use these, and RomP builds neither.
RCHEEVOS_UNUSED := src/rc_client_external.c src/rc_client_raintegration.c

# Replaces the bundled rcheevos with a release: the latest, or RCHEEVOS=v12.5.0.
update-rcheevos:
	@set -e; \
	tag="$(RCHEEVOS)"; \
	if [ -z "$$tag" ]; then \
		tag=$$(curl -fsSL https://api.github.com/repos/RetroAchievements/rcheevos/releases/latest \
			| sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p'); \
	fi; \
	test -n "$$tag"; \
	tmp=$$(mktemp -d); \
	trap 'rm -rf "$$tmp"' EXIT; \
	curl -fsSL "https://github.com/RetroAchievements/rcheevos/archive/refs/tags/$$tag.tar.gz" \
		| tar -xz -C "$$tmp" --strip-components 1; \
	rm -rf $(RCHEEVOS_DIR)/include $(RCHEEVOS_DIR)/src; \
	cp -R "$$tmp/include" "$$tmp/src" "$$tmp/LICENSE" $(RCHEEVOS_DIR)/; \
	rm -f $(addprefix $(RCHEEVOS_DIR)/,$(RCHEEVOS_UNUSED)); \
	echo "$$tag" > $(RCHEEVOS_DIR)/VERSION; \
	echo "rcheevos is now $$tag. Changes: https://github.com/RetroAchievements/rcheevos/releases/tag/$$tag"

-include signing/signing.mk
