PREFIX ?= $(HOME)/.local
BINDIR = $(PREFIX)/bin
DATADIR = $(PREFIX)/share
TARGET_DIR ?= $(if $(CARGO_TARGET_DIR),$(CARGO_TARGET_DIR),target)
PROFILE ?= release
OUTPUT = $(TARGET_DIR)/$(if $(filter dev,$(PROFILE)),debug,$(PROFILE))/deepin-screen-recorder
.PHONY: build install test
build:
	cargo build --locked --profile $(PROFILE) --target-dir "$(TARGET_DIR)"
test:
	cargo test --locked
	tests/desktop.sh
install: build
	install -Dm755 "$(OUTPUT)" "$(DESTDIR)$(BINDIR)/deepin-screen-recorder"
	ln -sf deepin-screen-recorder "$(DESTDIR)$(BINDIR)/deepin-screenshot"
	install -Dm644 data/deepin-screen-recorder.desktop "$(DESTDIR)$(DATADIR)/applications/deepin-screen-recorder.desktop"
	install -d "$(DESTDIR)$(DATADIR)/dbus-1/services"
	sed 's|@BINDIR@|$(BINDIR)|g' data/com.deepin.Screenshot.service.in > "$(DESTDIR)$(DATADIR)/dbus-1/services/com.deepin.Screenshot.service"
	install -Dm644 LICENSE "$(DESTDIR)$(DATADIR)/licenses/deepin-screen-recorder/LICENSE"
