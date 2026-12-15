PLUGIN   := cursorblur
CXX      ?= g++
CARGO    ?= cargo

CORE     := core/target/release/libcursorblur_core.a
SOURCES  := $(wildcard shim/*.cpp)
HEADERS  := $(wildcard shim/*.hpp shim/*.h)
OBJECTS  := $(patsubst shim/%.cpp,out/%.o,$(SOURCES))
OUTPUT   := out/$(PLUGIN).so

CXXFLAGS ?= -O2
CXXFLAGS += -std=c++26 -fPIC -Wall \
	$(shell pkg-config --cflags hyprland libdrm | sed 's#-I\([^ ]*/hyprland\)\($$\| \)#-I\1 -I\1/src #g') \
	$(shell pkg-config --cflags lua5.5 2>/dev/null || pkg-config --cflags lua 2>/dev/null || pkg-config --cflags lua5.4 2>/dev/null)
ifeq ($(CXX),g++)
	CXXFLAGS += --no-gnu-unique
endif
# keep the Rust runtime's symbols private to the plugin
LDFLAGS  += -Wl,--exclude-libs,ALL -Wl,--gc-sections -Wl,--as-needed

.PHONY: all check clean load unload

all: $(OUTPUT)

$(CORE): core/Cargo.toml $(wildcard core/src/*.rs)
	cd core && $(CARGO) build --release --offline

out/%.o: shim/%.cpp $(HEADERS)
	@mkdir -p out
	@echo "  CXX $<"
	@$(CXX) $(CXXFLAGS) -c $< -o $@

$(OUTPUT): $(OBJECTS) $(CORE)
	@echo "  LD  $@"
	@$(CXX) -shared $(OBJECTS) $(CORE) $(LDFLAGS) -lpthread -ldl -lm -o $@

check:
	cd core && $(CARGO) test --release --offline

clean:
	rm -rf out core/target

load: all
	hyprctl plugin load $(CURDIR)/$(OUTPUT)

unload:
	hyprctl plugin unload $(CURDIR)/$(OUTPUT)
