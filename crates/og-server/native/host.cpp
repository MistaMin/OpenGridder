// LV2 (lilv) and VST3 (module factory) hosting. The VST3 headers stay on
// Developer 2; this file is the host, not a copy of the SDK.
//
// VST2 is not implemented here. The VST2 SDK header is absent on this machine.

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <mutex>
#include <limits>
#include <string>
#include <vector>

#include <dlfcn.h>
#include <CoreFoundation/CoreFoundation.h>

#include <lilv/lilv.h>
#include <lv2/atom/atom.h>
#include <lv2/atom/forge.h>
#include <lv2/buf-size/buf-size.h>
#include <lv2/midi/midi.h>
#include <lv2/options/options.h>
#include <lv2/patch/patch.h>
#include <lv2/urid/urid.h>

#include "pluginterfaces/base/funknown.h"
#include "pluginterfaces/vst/ivstaudioprocessor.h"
#include "pluginterfaces/vst/ivsteditcontroller.h"
#include "pluginterfaces/vst/ivsthostapplication.h"
#include "pluginterfaces/gui/iplugview.h"
#include "pluginterfaces/vst/ivstmessage.h"
#include "pluginterfaces/vst/ivstmidicontrollers.h"
#include "pluginterfaces/vst/ivstparameterchanges.h"
#include "pluginterfaces/vst/ivstevents.h"
#include "pluginterfaces/vst/ivstprocesscontext.h"
#include <map>
#include <memory>
#include <clap/ext/gui.h>
#include <clap/ext/state.h>
#include "pluginterfaces/base/ibstream.h"

// ui_mac.mm: the editor window follows a plugin-initiated resize.
extern "C" void ag_ui_view_resized(void* nsview, int width, int height);

namespace {

constexpr int kAtomWords = 4096;

void copy_cstr(char* dest, size_t cap, const char* src) {
    if (cap == 0) {
        return;
    }
    if (src == nullptr) {
        dest[0] = 0;
        return;
    }
    std::snprintf(dest, cap, "%s", src);
}

bool skipped_name(const std::string& text) {
    std::string lower = text;
    for (char& ch : lower) {
        if (ch >= 'A' && ch <= 'Z') {
            ch = static_cast<char>(ch - 'A' + 'a');
        }
    }
    return lower.find("audiogridder") != std::string::npos || lower.find("opengridder") != std::string::npos;
}

std::string home_dir() {
    if (const char* home = std::getenv("HOME")) {
        return home;
    }
    return {};
}

float clampf(float value, float low, float high) {
    if (value < low) {
        return low;
    }
    if (value > high) {
        return high;
    }
    return value;
}

struct Catalog {
    char name[128];
    char company[128];
    char id[768];
    char format[16];
    int is_instrument;
};

// The DAW's play head, for the formats that take it with each block.
struct Transport {
    bool valid = false;
    double bpm = 120.0;
    int numerator = 4;
    int denominator = 4;
    int64_t samples = 0;
    double ppq = 0.0;
    bool playing = false;
};

// Three-byte MIDI messages waiting for the next block. Fixed size: filled on the audio thread.
struct MidiQueue {
    static constexpr int kCapacity = 512;
    uint8_t data[kCapacity][3] = {};
    int count = 0;
};

// --- LV2 ------------------------------------------------------------------------

struct Lv2Param {
    LV2_URID urid = 0;
    std::string name;
    float minimum = 0.0f;
    float maximum = 1.0f;
    float current = 0.0f;
    bool touched = false;
    bool automatable = true;
    int port = -1;  // control input port index; -1 for a patch:writable property
};

struct Lv2Plugin {
    LilvWorld* world = nullptr;
    LilvInstance* instance = nullptr;
    LV2_URID_Map urid_map{};
    LV2_Feature map_feature{};
    LV2_Feature options_feature{};
    LV2_Feature bounded_feature{};
    const LV2_Feature* features[4] = {};
    LV2_Options_Option options[4] = {};
    int32_t min_block = 1;
    int32_t max_block = 256;
    int32_t sequence_size = 8192;
    std::vector<std::string> uris;
    LV2_Atom_Forge forge{};
    std::vector<uint64_t> atom_in;
    std::vector<uint64_t> atom_out;
    std::vector<float> controls;
    std::vector<int> control_ports;
    std::vector<int> audio_in;
    std::vector<int> audio_out;
    int atom_in_port = -1;
    int atom_out_port = -1;
    std::vector<std::vector<float>> scratch_in;
    std::vector<std::vector<float>> scratch_out;
    std::vector<float> silence;
    std::vector<Lv2Param> params;
    LV2_URID patch_set = 0;
    LV2_URID patch_property = 0;
    LV2_URID patch_value = 0;
    int latency = 0;
    double sample_rate = 48000.0;
    Transport transport;
    MidiQueue midi;

    ~Lv2Plugin() {
        if (instance != nullptr) {
            lilv_instance_deactivate(instance);
            lilv_instance_free(instance);
        }
        if (world != nullptr) {
            lilv_world_free(world);
        }
    }
};

LV2_URID map_uri(LV2_URID_Map_Handle handle, const char* uri) {
    auto* self = static_cast<Lv2Plugin*>(handle);
    if (uri == nullptr) {
        return 0;
    }
    for (size_t index = 0; index < self->uris.size(); ++index) {
        if (self->uris[index] == uri) {
            return static_cast<LV2_URID>(index + 1);
        }
    }
    self->uris.emplace_back(uri);
    return static_cast<LV2_URID>(self->uris.size());
}

float node_float(LilvWorld* world, const LilvNode* subject, const char* predicate, float fallback) {
    LilvNode* pred = lilv_new_uri(world, predicate);
    LilvNodes* nodes = lilv_world_find_nodes(world, subject, pred, nullptr);
    float value = fallback;
    if (nodes != nullptr) {
        const LilvNode* first = lilv_nodes_get_first(nodes);
        if (first != nullptr && lilv_node_is_float(first)) {
            value = lilv_node_as_float(first);
        } else if (first != nullptr && lilv_node_is_int(first)) {
            value = static_cast<float>(lilv_node_as_int(first));
        }
        lilv_nodes_free(nodes);
    }
    lilv_node_free(pred);
    return value;
}

std::string node_string(LilvWorld* world, const LilvNode* subject, const char* predicate) {
    LilvNode* pred = lilv_new_uri(world, predicate);
    LilvNodes* nodes = lilv_world_find_nodes(world, subject, pred, nullptr);
    std::string value;
    if (nodes != nullptr) {
        const LilvNode* first = lilv_nodes_get_first(nodes);
        if (first != nullptr && lilv_node_is_string(first)) {
            if (const char* text = lilv_node_as_string(first)) {
                value = text;
            }
        }
        lilv_nodes_free(nodes);
    }
    lilv_node_free(pred);
    return value;
}

void load_lv2_bundles(LilvWorld* world) {
    const std::string roots[] = {
        "/Library/Audio/Plug-Ins/LV2",
        home_dir().empty() ? std::string() : home_dir() + "/Library/Audio/Plug-Ins/LV2",
    };
    for (const std::string& root : roots) {
        if (root.empty() || !std::filesystem::is_directory(root)) {
            continue;
        }
        for (const auto& entry : std::filesystem::directory_iterator(root)) {
            if (!entry.is_directory()) {
                continue;
            }
            const std::string name = entry.path().filename().string();
            if (name.size() < 4 || name.substr(name.size() - 4) != ".lv2") {
                continue;
            }
            if (skipped_name(name)) {
                continue;
            }
            std::string path = entry.path().string();
            if (path.back() != '/') {
                path.push_back('/');
            }
            LilvNode* bundle = lilv_new_file_uri(world, nullptr, path.c_str());
            if (bundle != nullptr) {
                lilv_world_load_bundle(world, bundle);
                lilv_node_free(bundle);
            }
        }
    }
}

void collect_lv2(std::vector<Catalog>& out, int cap) {
    LilvWorld* world = lilv_world_new();
    if (world == nullptr) {
        return;
    }
    load_lv2_bundles(world);
    const LilvPlugins* all = lilv_world_get_all_plugins(world);
    LILV_FOREACH (plugins, iter, all) {
        if (static_cast<int>(out.size()) >= cap) {
            break;
        }
        const LilvPlugin* plugin = lilv_plugins_get(all, iter);
        const LilvNode* uri_node = lilv_plugin_get_uri(plugin);
        const char* uri = uri_node != nullptr ? lilv_node_as_uri(uri_node) : nullptr;
        if (uri == nullptr || skipped_name(uri)) {
            continue;
        }
        LilvNode* name_node = lilv_plugin_get_name(plugin);
        const char* name = name_node != nullptr ? lilv_node_as_string(name_node) : uri;
        if (skipped_name(name != nullptr ? name : "")) {
            lilv_node_free(name_node);
            continue;
        }
        bool instrument = false;
        if (const LilvPluginClass* cls = lilv_plugin_get_class(plugin)) {
            if (const LilvNode* class_uri = lilv_plugin_class_get_uri(cls)) {
                if (const char* text = lilv_node_as_uri(class_uri)) {
                    instrument = std::strstr(text, "Instrument") != nullptr;
                }
            }
        }
        Catalog item{};
        copy_cstr(item.name, sizeof item.name, name);
        LilvNode* author = lilv_plugin_get_author_name(plugin);
        copy_cstr(item.company, sizeof item.company, author != nullptr ? lilv_node_as_string(author) : "LV2");
        lilv_node_free(author);
        std::string id = std::string("lv2:") + uri;
        if (id.size() >= sizeof item.id) {
            lilv_node_free(name_node);
            continue;
        }
        copy_cstr(item.id, sizeof item.id, id.c_str());
        copy_cstr(item.format, sizeof item.format, "LV2");
        item.is_instrument = instrument ? 1 : 0;
        out.push_back(item);
        lilv_node_free(name_node);
    }
    lilv_world_free(world);
}

Lv2Plugin* open_lv2(const char* id, float sample_rate, int max_block, int channels) {
    if (id == nullptr || std::strncmp(id, "lv2:", 4) != 0) {
        return nullptr;
    }
    const char* uri = id + 4;
    auto* self = new Lv2Plugin();
    self->world = lilv_world_new();
    if (self->world == nullptr) {
        delete self;
        return nullptr;
    }
    load_lv2_bundles(self->world);
    LilvNode* uri_node = lilv_new_uri(self->world, uri);
    const LilvPlugins* all = lilv_world_get_all_plugins(self->world);
    const LilvPlugin* plugin = lilv_plugins_get_by_uri(all, uri_node);
    lilv_node_free(uri_node);
    if (plugin == nullptr) {
        delete self;
        return nullptr;
    }

    self->max_block = std::max(1, max_block);
    self->sample_rate = sample_rate;
    self->urid_map.handle = self;
    self->urid_map.map = map_uri;
    self->map_feature.URI = LV2_URID__map;
    self->map_feature.data = &self->urid_map;
    self->bounded_feature.URI = LV2_BUF_SIZE__boundedBlockLength;
    self->bounded_feature.data = nullptr;
    self->options[0].context = LV2_OPTIONS_INSTANCE;
    self->options[0].subject = 0;
    self->options[0].key = map_uri(self, LV2_BUF_SIZE__minBlockLength);
    self->options[0].size = sizeof(int32_t);
    self->options[0].type = map_uri(self, LV2_ATOM__Int);
    self->options[0].value = &self->min_block;
    self->options[1].context = LV2_OPTIONS_INSTANCE;
    self->options[1].subject = 0;
    self->options[1].key = map_uri(self, LV2_BUF_SIZE__maxBlockLength);
    self->options[1].size = sizeof(int32_t);
    self->options[1].type = map_uri(self, LV2_ATOM__Int);
    self->options[1].value = &self->max_block;
    self->options[2].context = LV2_OPTIONS_INSTANCE;
    self->options[2].subject = 0;
    self->options[2].key = map_uri(self, LV2_BUF_SIZE__sequenceSize);
    self->options[2].size = sizeof(int32_t);
    self->options[2].type = map_uri(self, LV2_ATOM__Int);
    self->options[2].value = &self->sequence_size;
    std::memset(&self->options[3], 0, sizeof self->options[3]);
    self->options_feature.URI = LV2_OPTIONS__options;
    self->options_feature.data = self->options;
    self->features[0] = &self->map_feature;
    self->features[1] = &self->bounded_feature;
    self->features[2] = &self->options_feature;
    self->features[3] = nullptr;

    self->instance = lilv_plugin_instantiate(plugin, static_cast<double>(sample_rate), self->features);
    if (self->instance == nullptr) {
        delete self;
        return nullptr;
    }

    const uint32_t ports = lilv_plugin_get_num_ports(plugin);
    std::vector<float> minimum(ports, 0.0f);
    std::vector<float> maximum(ports, 1.0f);
    std::vector<float> defaults(ports, 0.0f);
    lilv_plugin_get_port_ranges_float(plugin, minimum.data(), maximum.data(), defaults.data());
    LilvNode* audio_uri = lilv_new_uri(self->world, LILV_URI_AUDIO_PORT);
    LilvNode* control_uri = lilv_new_uri(self->world, LILV_URI_CONTROL_PORT);
    LilvNode* input_uri = lilv_new_uri(self->world, LILV_URI_INPUT_PORT);
    LilvNode* output_uri = lilv_new_uri(self->world, LILV_URI_OUTPUT_PORT);
    LilvNode* atom_uri = lilv_new_uri(self->world, LV2_ATOM__AtomPort);
    self->controls.assign(ports, 0.0f);
    const int use_channels = std::clamp(channels, 1, 2);
    self->scratch_in.assign(static_cast<size_t>(use_channels), std::vector<float>(static_cast<size_t>(self->max_block), 0.0f));
    self->scratch_out.assign(2, std::vector<float>(static_cast<size_t>(self->max_block), 0.0f));
    self->silence.assign(static_cast<size_t>(self->max_block), 0.0f);
    self->atom_in.assign(kAtomWords, 0);
    self->atom_out.assign(kAtomWords, 0);

    for (uint32_t index = 0; index < ports; ++index) {
        const LilvPort* port = lilv_plugin_get_port_by_index(plugin, index);
        const bool is_input = lilv_port_is_a(plugin, port, input_uri);
        const bool is_output = lilv_port_is_a(plugin, port, output_uri);
        const char* symbol = lilv_node_as_string(lilv_port_get_symbol(plugin, port));
        if (lilv_port_is_a(plugin, port, audio_uri) && is_input) {
            self->audio_in.push_back(static_cast<int>(index));
            float* buffer = self->audio_in.size() <= self->scratch_in.size()
                ? self->scratch_in[self->audio_in.size() - 1].data()
                : self->silence.data();
            lilv_instance_connect_port(self->instance, index, buffer);
        } else if (lilv_port_is_a(plugin, port, audio_uri) && is_output) {
            self->audio_out.push_back(static_cast<int>(index));
            float* buffer = self->audio_out.size() <= self->scratch_out.size()
                ? self->scratch_out[self->audio_out.size() - 1].data()
                : self->silence.data();
            lilv_instance_connect_port(self->instance, index, buffer);
        } else if (lilv_port_is_a(plugin, port, atom_uri) && is_input && self->atom_in_port < 0) {
            self->atom_in_port = static_cast<int>(index);
            lilv_instance_connect_port(self->instance, index, self->atom_in.data());
        } else if (lilv_port_is_a(plugin, port, atom_uri) && is_output && self->atom_out_port < 0) {
            self->atom_out_port = static_cast<int>(index);
            lilv_instance_connect_port(self->instance, index, self->atom_out.data());
        } else if (lilv_port_is_a(plugin, port, control_uri)) {
            float value = defaults[index];
            if (!std::isfinite(value)) {
                value = 0.0f;
            }
            if (symbol != nullptr && std::strcmp(symbol, "enabled") == 0) {
                value = 1.0f;
            }
            if (symbol != nullptr && std::strcmp(symbol, "freeWheeling") == 0) {
                value = 0.0f;
            }
            self->controls[index] = value;
            lilv_instance_connect_port(self->instance, index, &self->controls[index]);
            if (is_output && symbol != nullptr && std::strcmp(symbol, "latency") == 0) {
                self->control_ports.push_back(static_cast<int>(index));
            }
        }
    }
    lilv_node_free(audio_uri);
    lilv_node_free(control_uri);
    lilv_node_free(input_uri);
    lilv_node_free(output_uri);
    lilv_node_free(atom_uri);

    lv2_atom_forge_init(&self->forge, &self->urid_map);
    self->patch_set = map_uri(self, LV2_PATCH__Set);
    self->patch_property = map_uri(self, LV2_PATCH__property);
    self->patch_value = map_uri(self, LV2_PATCH__value);

    LilvNode* writable = lilv_new_uri(self->world, LV2_PATCH__writable);
    LilvNodes* params = lilv_plugin_get_value(plugin, writable);
    lilv_node_free(writable);
    if (params != nullptr) {
        LILV_FOREACH (nodes, iter, params) {
            const LilvNode* param = lilv_nodes_get(params, iter);
            if (param == nullptr || !lilv_node_is_uri(param)) {
                continue;
            }
            Lv2Param described;
            const char* param_uri = lilv_node_as_uri(param);
            described.urid = map_uri(self, param_uri);
            described.minimum = node_float(self->world, param, "http://lv2plug.in/ns/lv2core#minimum", 0.0f);
            described.maximum = node_float(self->world, param, "http://lv2plug.in/ns/lv2core#maximum", 1.0f);
            if (!(described.maximum > described.minimum)) {
                described.minimum = 0.0f;
                described.maximum = 1.0f;
            }
            described.current = node_float(self->world, param, "http://lv2plug.in/ns/lv2core#default", described.minimum);
            described.name = node_string(self->world, param, "http://www.w3.org/2000/01/rdf-schema#label");
            if (described.name.empty() && param_uri != nullptr) {
                described.name = param_uri;
            }
            self->params.push_back(std::move(described));
        }
        lilv_nodes_free(params);
    }

    // A plug-in with no patch:writable properties (HybridEQ 2.0) exposes its parameters as
    // control input ports. Without this the host listed no parameters at all.
    if (self->params.empty()) {
        LilvNode* control = lilv_new_uri(self->world, LILV_URI_CONTROL_PORT);
        LilvNode* input = lilv_new_uri(self->world, LILV_URI_INPUT_PORT);
        for (uint32_t index = 0; index < ports; ++index) {
            const LilvPort* port = lilv_plugin_get_port_by_index(plugin, index);
            if (!lilv_port_is_a(plugin, port, control) || !lilv_port_is_a(plugin, port, input)) {
                continue;
            }
            const char* symbol = lilv_node_as_string(lilv_port_get_symbol(plugin, port));
            if (symbol != nullptr && (std::strcmp(symbol, "enabled") == 0 || std::strcmp(symbol, "freeWheeling") == 0)) {
                continue;  // host-driven, not user parameters
            }
            Lv2Param described;
            described.port = static_cast<int>(index);
            described.minimum = minimum[index];
            described.maximum = maximum[index];
            if (!std::isfinite(described.minimum) || !std::isfinite(described.maximum) || !(described.maximum > described.minimum)) {
                described.minimum = 0.0f;
                described.maximum = 1.0f;
            }
            described.current = self->controls[index];
            LilvNode* name = lilv_port_get_name(plugin, port);
            described.name = name != nullptr ? lilv_node_as_string(name) : (symbol != nullptr ? symbol : "");
            lilv_node_free(name);
            self->params.push_back(std::move(described));
        }
        lilv_node_free(control);
        lilv_node_free(input);
    }

    lilv_instance_activate(self->instance);
    return self;
}

void forge_lv2_sets(Lv2Plugin* self) {
    const size_t bytes = self->atom_in.size() * sizeof(uint64_t);
    lv2_atom_forge_set_buffer(&self->forge, reinterpret_cast<uint8_t*>(self->atom_in.data()), bytes);
    LV2_Atom_Forge_Frame frame;
    lv2_atom_forge_sequence_head(&self->forge, &frame, 0);
    if (self->transport.valid) {
        const Transport& t = self->transport;
        const double per_bar = std::max(1, t.numerator) * 4.0 / std::max(1, t.denominator);
        const double bar = std::floor(t.ppq / per_bar);
        lv2_atom_forge_frame_time(&self->forge, 0);
        LV2_Atom_Forge_Frame object;
        lv2_atom_forge_object(&self->forge, &object, 0, map_uri(self, "http://lv2plug.in/ns/ext/time#Position"));
        const auto key = [self](const char* name) {
            lv2_atom_forge_key(&self->forge, map_uri(self, name));
        };
        key("http://lv2plug.in/ns/ext/time#frame");
        lv2_atom_forge_long(&self->forge, t.samples);
        key("http://lv2plug.in/ns/ext/time#speed");
        lv2_atom_forge_float(&self->forge, t.playing ? 1.0f : 0.0f);
        key("http://lv2plug.in/ns/ext/time#beatsPerMinute");
        lv2_atom_forge_float(&self->forge, static_cast<float>(t.bpm));
        key("http://lv2plug.in/ns/ext/time#beatsPerBar");
        lv2_atom_forge_float(&self->forge, static_cast<float>(t.numerator));
        key("http://lv2plug.in/ns/ext/time#beatUnit");
        lv2_atom_forge_int(&self->forge, t.denominator);
        key("http://lv2plug.in/ns/ext/time#bar");
        lv2_atom_forge_long(&self->forge, static_cast<int64_t>(bar));
        key("http://lv2plug.in/ns/ext/time#barBeat");
        lv2_atom_forge_float(&self->forge, static_cast<float>((t.ppq - bar * per_bar) * t.denominator / 4.0));
        lv2_atom_forge_pop(&self->forge, &object);
    }
    for (const Lv2Param& param : self->params) {
        if (param.port >= 0 || !param.touched) {
            continue;
        }
        lv2_atom_forge_frame_time(&self->forge, 0);
        LV2_Atom_Forge_Frame object;
        lv2_atom_forge_object(&self->forge, &object, 0, self->patch_set);
        lv2_atom_forge_key(&self->forge, self->patch_property);
        lv2_atom_forge_urid(&self->forge, param.urid);
        lv2_atom_forge_key(&self->forge, self->patch_value);
        lv2_atom_forge_float(&self->forge, param.current);
        lv2_atom_forge_pop(&self->forge, &object);
    }
    const LV2_URID midi_event = map_uri(self, LV2_MIDI__MidiEvent);
    for (int index = 0; index < self->midi.count; ++index) {
        lv2_atom_forge_frame_time(&self->forge, 0);
        lv2_atom_forge_atom(&self->forge, 3, midi_event);
        lv2_atom_forge_write(&self->forge, self->midi.data[index], 3);
    }
    self->midi.count = 0;
    lv2_atom_forge_pop(&self->forge, &frame);

    auto* sequence = reinterpret_cast<LV2_Atom_Sequence*>(self->atom_out.data());
    sequence->atom.type = self->forge.Sequence;
    sequence->atom.size = static_cast<uint32_t>(self->atom_out.size() * sizeof(uint64_t) - sizeof(LV2_Atom));
}

void process_lv2(Lv2Plugin* self, float** audio, int channels, int frames) {
    frames = std::max(0, std::min(frames, self->max_block));
    const int count = std::min(channels, static_cast<int>(self->scratch_in.size()));
    for (int channel = 0; channel < count; ++channel) {
        std::memcpy(self->scratch_in[static_cast<size_t>(channel)].data(), audio[channel], static_cast<size_t>(frames) * sizeof(float));
    }
    for (auto& channel : self->scratch_out) {
        std::fill(channel.begin(), channel.begin() + frames, 0.0f);
    }
    forge_lv2_sets(self);
    lilv_instance_run(self->instance, static_cast<uint32_t>(frames));
    const int outs = std::min(count, static_cast<int>(self->scratch_out.size()));
    for (int channel = 0; channel < outs; ++channel) {
        std::memcpy(audio[channel], self->scratch_out[static_cast<size_t>(channel)].data(), static_cast<size_t>(frames) * sizeof(float));
    }
    for (int port : self->control_ports) {
        if (port >= 0 && static_cast<size_t>(port) < self->controls.size()) {
            self->latency = static_cast<int>(self->controls[static_cast<size_t>(port)]);
        }
    }
}

// --- VST3 -----------------------------------------------------------------------

// IAttributeList and IMessage, which IHostApplication::createInstance must provide:
// processors and controllers send each other messages through them (iZotope Ozone
// dereferences the result unchecked and crashed the server when it was NULL).
#define AG_FUNKNOWN_REFCOUNT(Class)                                                                         \
    Steinberg::uint32 PLUGIN_API Class::addRef() {                                                        \
        return static_cast<Steinberg::uint32>(__atomic_add_fetch(&__funknownRefCount, 1, __ATOMIC_ACQ_REL)); \
    }                                                                                                      \
    Steinberg::uint32 PLUGIN_API Class::release() {                                                       \
        const int next = __atomic_sub_fetch(&__funknownRefCount, 1, __ATOMIC_ACQ_REL);                     \
        if (next == 0) {                                                                                   \
            delete this;                                                                                   \
            return 0;                                                                                      \
        }                                                                                                  \
        return static_cast<Steinberg::uint32>(next);                                                       \
    }

class HostAttributeList : public Steinberg::Vst::IAttributeList {
public:
    HostAttributeList() { FUNKNOWN_CTOR }
    virtual ~HostAttributeList() { FUNKNOWN_DTOR }
    DECLARE_FUNKNOWN_METHODS

    Steinberg::tresult PLUGIN_API setInt(AttrID id, Steinberg::int64 value) override {
        if (id == nullptr) return Steinberg::kInvalidArgument;
        ints_[id] = value;
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API getInt(AttrID id, Steinberg::int64& value) override {
        auto it = id ? ints_.find(id) : ints_.end();
        if (it == ints_.end()) return Steinberg::kResultFalse;
        value = it->second;
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API setFloat(AttrID id, double value) override {
        if (id == nullptr) return Steinberg::kInvalidArgument;
        floats_[id] = value;
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API getFloat(AttrID id, double& value) override {
        auto it = id ? floats_.find(id) : floats_.end();
        if (it == floats_.end()) return Steinberg::kResultFalse;
        value = it->second;
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API setString(AttrID id, const Steinberg::Vst::TChar* text) override {
        if (id == nullptr || text == nullptr) return Steinberg::kInvalidArgument;
        std::u16string value;
        for (const Steinberg::Vst::TChar* c = text; *c; ++c) value.push_back(static_cast<char16_t>(*c));
        strings_[id] = value;
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API getString(AttrID id, Steinberg::Vst::TChar* text, Steinberg::uint32 size_bytes) override {
        auto it = id ? strings_.find(id) : strings_.end();
        if (it == strings_.end() || text == nullptr || size_bytes < sizeof(Steinberg::Vst::TChar)) return Steinberg::kResultFalse;
        const size_t cap = size_bytes / sizeof(Steinberg::Vst::TChar);
        const size_t count = std::min(cap - 1, it->second.size());
        for (size_t i = 0; i < count; ++i) text[i] = static_cast<Steinberg::Vst::TChar>(it->second[i]);
        text[count] = 0;
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API setBinary(AttrID id, const void* data, Steinberg::uint32 size_bytes) override {
        if (id == nullptr || (data == nullptr && size_bytes > 0)) return Steinberg::kInvalidArgument;
        const auto* bytes = static_cast<const char*>(data);
        binaries_[id] = std::vector<char>(bytes, bytes + size_bytes);
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API getBinary(AttrID id, const void*& data, Steinberg::uint32& size_bytes) override {
        auto it = id ? binaries_.find(id) : binaries_.end();
        if (it == binaries_.end()) return Steinberg::kResultFalse;
        data = it->second.data();
        size_bytes = static_cast<Steinberg::uint32>(it->second.size());
        return Steinberg::kResultOk;
    }

private:
    std::map<std::string, Steinberg::int64> ints_;
    std::map<std::string, double> floats_;
    std::map<std::string, std::u16string> strings_;
    std::map<std::string, std::vector<char>> binaries_;
};
AG_FUNKNOWN_REFCOUNT(HostAttributeList)
Steinberg::tresult PLUGIN_API HostAttributeList::queryInterface(const Steinberg::TUID iid, void** obj) {
    QUERY_INTERFACE(iid, obj, Steinberg::FUnknown::iid, Steinberg::Vst::IAttributeList)
    QUERY_INTERFACE(iid, obj, Steinberg::Vst::IAttributeList::iid, Steinberg::Vst::IAttributeList)
    if (obj != nullptr) *obj = nullptr;
    return Steinberg::kNoInterface;
}

class HostMessage : public Steinberg::Vst::IMessage {
public:
    HostMessage() : attributes_(new HostAttributeList()) { FUNKNOWN_CTOR }
    virtual ~HostMessage() {
        attributes_->release();
        FUNKNOWN_DTOR
    }
    DECLARE_FUNKNOWN_METHODS

    Steinberg::FIDString PLUGIN_API getMessageID() override { return id_.c_str(); }
    void PLUGIN_API setMessageID(Steinberg::FIDString id) override { id_ = id ? id : ""; }
    Steinberg::Vst::IAttributeList* PLUGIN_API getAttributes() override { return attributes_; }

private:
    std::string id_;
    HostAttributeList* attributes_;
};
AG_FUNKNOWN_REFCOUNT(HostMessage)
Steinberg::tresult PLUGIN_API HostMessage::queryInterface(const Steinberg::TUID iid, void** obj) {
    QUERY_INTERFACE(iid, obj, Steinberg::FUnknown::iid, Steinberg::Vst::IMessage)
    QUERY_INTERFACE(iid, obj, Steinberg::Vst::IMessage::iid, Steinberg::Vst::IMessage)
    if (obj != nullptr) *obj = nullptr;
    return Steinberg::kNoInterface;
}

// Parameter changes waiting for the next process() call: from the host (OpenGridder, a
// restored session) and from the plugin's own editor (IComponentHandler::performEdit). The
// audio thread only try-locks it, so a busy writer delays a change by a block, never blocks.
struct ParamInbox {
    std::mutex mutex;
    std::vector<std::pair<uint32_t, double>> items;
    void push(uint32_t id, double value) {
        std::lock_guard<std::mutex> lock(mutex);
        for (auto& item : items) {
            if (item.first == id) {
                item.second = value;
                return;
            }
        }
        items.emplace_back(id, value);
    }
};

class HostApp : public Steinberg::Vst::IHostApplication, public Steinberg::Vst::IComponentHandler {
public:
    HostApp() { FUNKNOWN_CTOR }
    virtual ~HostApp() { FUNKNOWN_DTOR }
    DECLARE_FUNKNOWN_METHODS

    Steinberg::tresult PLUGIN_API getName(Steinberg::Vst::String128 name) override {
        static const char text[] = "AudioGridder";
        for (int index = 0; index < 128; ++index) {
            name[index] = text[index];
            if (text[index] == 0) {
                break;
            }
        }
        return Steinberg::kResultOk;
    }

    Steinberg::tresult PLUGIN_API createInstance(Steinberg::TUID cid, Steinberg::TUID iid, void** obj) override {
        if (obj == nullptr) {
            return Steinberg::kInvalidArgument;
        }
        *obj = nullptr;
        using Steinberg::FUnknownPrivate::iidEqual;
        if (iidEqual(cid, Steinberg::Vst::IMessage::iid) && iidEqual(iid, Steinberg::Vst::IMessage::iid)) {
            *obj = static_cast<Steinberg::Vst::IMessage*>(new HostMessage());
            return Steinberg::kResultOk;
        }
        if (iidEqual(cid, Steinberg::Vst::IAttributeList::iid) && iidEqual(iid, Steinberg::Vst::IAttributeList::iid)) {
            *obj = static_cast<Steinberg::Vst::IAttributeList*>(new HostAttributeList());
            return Steinberg::kResultOk;
        }
        return Steinberg::kNotImplemented;
    }

    Steinberg::tresult PLUGIN_API beginEdit(Steinberg::Vst::ParamID) override { return Steinberg::kResultOk; }
    // The plugin's editor changed a parameter: the processor must hear it too (VST3 hosts
    // pass controller edits to the processor as parameter changes in process()).
    Steinberg::tresult PLUGIN_API performEdit(Steinberg::Vst::ParamID id, Steinberg::Vst::ParamValue value) override {
        if (inbox != nullptr) inbox->push(id, value);
        return Steinberg::kResultOk;
    }
    ParamInbox* inbox = nullptr;
    Steinberg::tresult PLUGIN_API endEdit(Steinberg::Vst::ParamID) override { return Steinberg::kResultOk; }
    Steinberg::tresult PLUGIN_API restartComponent(Steinberg::int32) override { return Steinberg::kResultOk; }
};

Steinberg::uint32 PLUGIN_API HostApp::addRef() {
    return static_cast<Steinberg::uint32>(__atomic_add_fetch(&__funknownRefCount, 1, __ATOMIC_ACQ_REL));
}

Steinberg::uint32 PLUGIN_API HostApp::release() {
    const int next = __atomic_sub_fetch(&__funknownRefCount, 1, __ATOMIC_ACQ_REL);
    if (next == 0) {
        delete this;
        return 0;
    }
    return static_cast<Steinberg::uint32>(next);
}

Steinberg::tresult PLUGIN_API HostApp::queryInterface(const Steinberg::TUID iid, void** obj) {
    QUERY_INTERFACE(iid, obj, Steinberg::FUnknown::iid, Steinberg::Vst::IHostApplication)
    QUERY_INTERFACE(iid, obj, Steinberg::Vst::IHostApplication::iid, Steinberg::Vst::IHostApplication)
    QUERY_INTERFACE(iid, obj, Steinberg::Vst::IComponentHandler::iid, Steinberg::Vst::IComponentHandler)
    if (obj != nullptr) {
        *obj = nullptr;
    }
    return Steinberg::kNoInterface;
}

// IPlugFrame for one open VST3 editor: plugin-initiated resizes resize the window.
class PlugFrame : public Steinberg::IPlugFrame {
public:
    explicit PlugFrame(void* parent) : parent_(parent) { FUNKNOWN_CTOR }
    virtual ~PlugFrame() { FUNKNOWN_DTOR }
    DECLARE_FUNKNOWN_METHODS

    Steinberg::tresult PLUGIN_API resizeView(Steinberg::IPlugView* view, Steinberg::ViewRect* rect) override {
        if (view == nullptr || rect == nullptr) {
            return Steinberg::kInvalidArgument;
        }
        ag_ui_view_resized(parent_, rect->getWidth(), rect->getHeight());
        view->onSize(rect);
        return Steinberg::kResultOk;
    }

private:
    void* parent_;
};

Steinberg::uint32 PLUGIN_API PlugFrame::addRef() {
    return static_cast<Steinberg::uint32>(__atomic_add_fetch(&__funknownRefCount, 1, __ATOMIC_ACQ_REL));
}

Steinberg::uint32 PLUGIN_API PlugFrame::release() {
    const int next = __atomic_sub_fetch(&__funknownRefCount, 1, __ATOMIC_ACQ_REL);
    if (next == 0) {
        delete this;
        return 0;
    }
    return static_cast<Steinberg::uint32>(next);
}

Steinberg::tresult PLUGIN_API PlugFrame::queryInterface(const Steinberg::TUID iid, void** obj) {
    QUERY_INTERFACE(iid, obj, Steinberg::FUnknown::iid, Steinberg::IPlugFrame)
    QUERY_INTERFACE(iid, obj, Steinberg::IPlugFrame::iid, Steinberg::IPlugFrame)
    if (obj != nullptr) {
        *obj = nullptr;
    }
    return Steinberg::kNoInterface;
}

// A growable in-memory IBStream for IComponent/IEditController getState and setState.
class MemoryStream : public Steinberg::IBStream {
public:
    MemoryStream() { FUNKNOWN_CTOR }
    MemoryStream(const uint8_t* data, size_t len) : bytes_(data, data + len) { FUNKNOWN_CTOR }
    virtual ~MemoryStream() { FUNKNOWN_DTOR }
    DECLARE_FUNKNOWN_METHODS

    Steinberg::tresult PLUGIN_API read(void* buffer, Steinberg::int32 count, Steinberg::int32* done) override {
        const int64_t n = std::max<int64_t>(0, std::min<int64_t>(count, static_cast<int64_t>(bytes_.size()) - pos_));
        if (n > 0) std::memcpy(buffer, bytes_.data() + pos_, static_cast<size_t>(n));
        pos_ += n;
        if (done) *done = static_cast<Steinberg::int32>(n);
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API write(void* buffer, Steinberg::int32 count, Steinberg::int32* done) override {
        if (count < 0) return Steinberg::kInvalidArgument;
        if (pos_ + count > static_cast<int64_t>(bytes_.size())) bytes_.resize(static_cast<size_t>(pos_ + count));
        std::memcpy(bytes_.data() + pos_, buffer, static_cast<size_t>(count));
        pos_ += count;
        if (done) *done = count;
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API seek(Steinberg::int64 position, Steinberg::int32 mode, Steinberg::int64* result) override {
        int64_t next = mode == kIBSeekSet ? position : mode == kIBSeekCur ? pos_ + position : static_cast<int64_t>(bytes_.size()) + position;
        if (next < 0) return Steinberg::kResultFalse;
        pos_ = next;
        if (result) *result = pos_;
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API tell(Steinberg::int64* position) override {
        if (position) *position = pos_;
        return Steinberg::kResultOk;
    }
    const std::vector<uint8_t>& bytes() const { return bytes_; }
    void rewind() { pos_ = 0; }

private:
    std::vector<uint8_t> bytes_;
    int64_t pos_ = 0;
};
AG_FUNKNOWN_REFCOUNT(MemoryStream)
Steinberg::tresult PLUGIN_API MemoryStream::queryInterface(const Steinberg::TUID iid, void** obj) {
    QUERY_INTERFACE(iid, obj, Steinberg::FUnknown::iid, Steinberg::IBStream)
    QUERY_INTERFACE(iid, obj, Steinberg::IBStream::iid, Steinberg::IBStream)
    if (obj != nullptr) *obj = nullptr;
    return Steinberg::kNoInterface;
}

// IParameterChanges for one process() call: one point per parameter at sample offset 0.
// Storage is preallocated, so building it on the audio thread does not allocate.
class Vst3ParamQueue : public Steinberg::Vst::IParamValueQueue {
public:
    Steinberg::tresult PLUGIN_API queryInterface(const Steinberg::TUID, void** obj) override {
        *obj = nullptr;
        return Steinberg::kNoInterface;
    }
    Steinberg::uint32 PLUGIN_API addRef() override { return 1; }
    Steinberg::uint32 PLUGIN_API release() override { return 1; }
    Steinberg::Vst::ParamID PLUGIN_API getParameterId() override { return id; }
    Steinberg::int32 PLUGIN_API getPointCount() override { return 1; }
    Steinberg::tresult PLUGIN_API getPoint(Steinberg::int32 index, Steinberg::int32& offset, Steinberg::Vst::ParamValue& out) override {
        if (index != 0) return Steinberg::kResultFalse;
        offset = 0;
        out = value;
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API addPoint(Steinberg::int32, Steinberg::Vst::ParamValue, Steinberg::int32&) override {
        return Steinberg::kResultFalse;
    }
    Steinberg::Vst::ParamID id = 0;
    double value = 0.0;
};

class Vst3ParamChanges : public Steinberg::Vst::IParameterChanges {
public:
    Vst3ParamChanges() { queues.resize(256); }
    Steinberg::tresult PLUGIN_API queryInterface(const Steinberg::TUID, void** obj) override {
        *obj = nullptr;
        return Steinberg::kNoInterface;
    }
    Steinberg::uint32 PLUGIN_API addRef() override { return 1; }
    Steinberg::uint32 PLUGIN_API release() override { return 1; }
    Steinberg::int32 PLUGIN_API getParameterCount() override { return count; }
    Steinberg::Vst::IParamValueQueue* PLUGIN_API getParameterData(Steinberg::int32 index) override {
        return index >= 0 && index < count ? &queues[static_cast<size_t>(index)] : nullptr;
    }
    Steinberg::Vst::IParamValueQueue* PLUGIN_API addParameterData(const Steinberg::Vst::ParamID&, Steinberg::int32&) override {
        return nullptr;
    }
    // Move what is waiting in the inbox into this block's changes (try-lock: never blocks).
    void take(ParamInbox& inbox) {
        count = 0;
        if (!inbox.mutex.try_lock()) return;
        for (const auto& item : inbox.items) {
            if (count >= static_cast<Steinberg::int32>(queues.size())) break;
            queues[static_cast<size_t>(count)].id = item.first;
            queues[static_cast<size_t>(count)].value = item.second;
            ++count;
        }
        inbox.items.clear();
        inbox.mutex.unlock();
    }
    void set(Steinberg::Vst::ParamID id, double value) {
        for (Steinberg::int32 index = 0; index < count; ++index) {
            if (queues[static_cast<size_t>(index)].id == id) {
                queues[static_cast<size_t>(index)].value = value;
                return;
            }
        }
        if (count >= static_cast<Steinberg::int32>(queues.size())) return;
        queues[static_cast<size_t>(count)].id = id;
        queues[static_cast<size_t>(count)].value = value;
        ++count;
    }
    std::vector<Vst3ParamQueue> queues;
    Steinberg::int32 count = 0;
};

// Output parameter changes from process(): accepted and dropped (the controller reports edits itself).
class Vst3SinkQueue : public Steinberg::Vst::IParamValueQueue {
public:
    Steinberg::tresult PLUGIN_API queryInterface(const Steinberg::TUID, void** obj) override {
        *obj = nullptr;
        return Steinberg::kNoInterface;
    }
    Steinberg::uint32 PLUGIN_API addRef() override { return 1; }
    Steinberg::uint32 PLUGIN_API release() override { return 1; }
    Steinberg::Vst::ParamID PLUGIN_API getParameterId() override { return 0; }
    Steinberg::int32 PLUGIN_API getPointCount() override { return 0; }
    Steinberg::tresult PLUGIN_API getPoint(Steinberg::int32, Steinberg::int32&, Steinberg::Vst::ParamValue&) override {
        return Steinberg::kResultFalse;
    }
    Steinberg::tresult PLUGIN_API addPoint(Steinberg::int32, Steinberg::Vst::ParamValue, Steinberg::int32& index) override {
        index = 0;
        return Steinberg::kResultOk;
    }
};

class Vst3SinkChanges : public Steinberg::Vst::IParameterChanges {
public:
    Steinberg::tresult PLUGIN_API queryInterface(const Steinberg::TUID, void** obj) override {
        *obj = nullptr;
        return Steinberg::kNoInterface;
    }
    Steinberg::uint32 PLUGIN_API addRef() override { return 1; }
    Steinberg::uint32 PLUGIN_API release() override { return 1; }
    Steinberg::int32 PLUGIN_API getParameterCount() override { return 0; }
    Steinberg::Vst::IParamValueQueue* PLUGIN_API getParameterData(Steinberg::int32) override { return nullptr; }
    Steinberg::Vst::IParamValueQueue* PLUGIN_API addParameterData(const Steinberg::Vst::ParamID&, Steinberg::int32& index) override {
        index = 0;
        return &queue;
    }
    Vst3SinkQueue queue;
};

// The notes for one block; events the plug-in sends out are dropped.
class Vst3EventList : public Steinberg::Vst::IEventList {
public:
    Steinberg::tresult PLUGIN_API queryInterface(const Steinberg::TUID, void** obj) override {
        *obj = nullptr;
        return Steinberg::kNoInterface;
    }
    Steinberg::uint32 PLUGIN_API addRef() override { return 1; }
    Steinberg::uint32 PLUGIN_API release() override { return 1; }
    Steinberg::int32 PLUGIN_API getEventCount() override { return count; }
    Steinberg::tresult PLUGIN_API getEvent(Steinberg::int32 index, Steinberg::Vst::Event& out) override {
        if (index < 0 || index >= count) return Steinberg::kResultFalse;
        out = events[static_cast<size_t>(index)];
        return Steinberg::kResultOk;
    }
    Steinberg::tresult PLUGIN_API addEvent(Steinberg::Vst::Event&) override { return Steinberg::kResultOk; }
    std::vector<Steinberg::Vst::Event> events = std::vector<Steinberg::Vst::Event>(MidiQueue::kCapacity);
    Steinberg::int32 count = 0;
};

// Buffers for one audio bus. process() gets every bus the plug-in declares, as JUCE and the
// SDK's HostProcessData do; a plug-in that reads its sidechain bus must not find it missing.
struct Vst3BusBuffers {
    std::vector<std::vector<float>> channels;
    std::vector<float*> pointers;
};

struct Vst3Param {
    Steinberg::Vst::ParamID id = 0;
    std::string name;
    double current = 0.0;
    bool automatable = false;
};

struct Vst3Plugin {
    void* library = nullptr;
    HostApp* host = nullptr;
    Steinberg::IPluginFactory* factory = nullptr;
    Steinberg::Vst::IComponent* component = nullptr;
    Steinberg::Vst::IAudioProcessor* processor = nullptr;
    Steinberg::Vst::IEditController* controller = nullptr;
    Steinberg::Vst::IEditControllerHostEditing* controller2 = nullptr;
    Steinberg::Vst::IConnectionPoint* component_point = nullptr;
    Steinberg::Vst::IConnectionPoint* controller_point = nullptr;
    bool separate_controller = false;
    Steinberg::IPlugView* view = nullptr;   // open editor, main thread only
    ParamInbox inbox;
    Vst3ParamChanges changes;
    PlugFrame* frame = nullptr;
    int max_block = 256;
    int channels = 2;
    int latency = 0;
    std::vector<Vst3Param> params;
    std::vector<std::vector<float>> scratch_in;
    std::vector<std::vector<float>> scratch_out;
    std::vector<Vst3BusBuffers> in_bus_buffers;
    std::vector<Vst3BusBuffers> out_bus_buffers;
    std::vector<Steinberg::Vst::AudioBusBuffers> in_buses;
    std::vector<Steinberg::Vst::AudioBusBuffers> out_buses;
    Vst3SinkChanges output_changes;
    Vst3EventList input_events;
    Vst3EventList output_events;
    MidiQueue midi;
    // Controller assignments (IMidiMapping) for channel messages: 128 controllers,
    // channel pressure and pitch bend, per channel. kNoParamId where unassigned.
    std::vector<Steinberg::Vst::ParamID> midi_map;
    Steinberg::Vst::ProcessContext context{};
    bool transport_from_host = false;   // the DAW's play head arrived; otherwise time is ours

    void close_editor() {
        if (view != nullptr) {
            view->setFrame(nullptr);
            view->removed();
            view->release();
            view = nullptr;
        }
        if (frame != nullptr) {
            frame->release();
            frame = nullptr;
        }
    }

    ~Vst3Plugin() {
        close_editor();
        if (processor != nullptr) {
            processor->setProcessing(0);
        }
        if (component != nullptr) {
            component->setActive(0);
        }
        if (component_point != nullptr && controller_point != nullptr) {
            component_point->disconnect(controller_point);
            controller_point->disconnect(component_point);
        }
        if (component_point != nullptr) {
            component_point->release();
        }
        if (controller_point != nullptr) {
            controller_point->release();
        }
        if (controller2 != nullptr) {
            controller2->release();
        }
        if (controller != nullptr) {
            controller->setComponentHandler(nullptr);
            if (separate_controller) {
                controller->terminate();
            }
            controller->release();
        }
        if (processor != nullptr) {
            processor->release();
        }
        if (component != nullptr) {
            component->terminate();
            component->release();
        }
        if (factory != nullptr) {
            factory->release();
        }
        if (host != nullptr) {
            host->release();
        }
        // The module stays loaded and entered (load_factory): no bundleExit, no dlclose.
    }
};

std::string vst3_binary(const std::filesystem::path& bundle) {
    const std::filesystem::path macos = bundle / "Contents" / "MacOS";
    if (!std::filesystem::is_directory(macos)) {
        return {};
    }
    for (const auto& entry : std::filesystem::directory_iterator(macos)) {
        if (entry.is_regular_file()) {
            return entry.path().string();
        }
    }
    return {};
}

void utf16_to_utf8(const Steinberg::Vst::String128 text, char* dest, size_t cap) {
    size_t written = 0;
    for (int index = 0; index < 128 && text[index] != 0 && written + 1 < cap; ++index) {
        const unsigned int code = text[index];
        if (code < 128) {
            dest[written++] = static_cast<char>(code);
        } else {
            dest[written++] = '?';
        }
    }
    if (cap > 0) {
        dest[written] = 0;
    }
}

struct LoadedFactory {
    void* library = nullptr;
    Steinberg::IPluginFactory* factory = nullptr;
};

LoadedFactory load_factory_uncached(const std::string& binary);

// Modules load once and stay loaded for the life of the server, as in JUCE's VST3 host
// (AudioGridder): bundleEntry runs once per module and bundleExit never runs. Calling
// bundleEntry/bundleExit per instance tore down a JUCE plug-in's runtime (Acustica's NUW)
// while other instances of it were alive, and the next one deadlocked when it closed.
// Each caller gets its own reference to the factory and releases it.
LoadedFactory load_factory(const std::string& binary) {
    static std::mutex mutex;
    static std::map<std::string, LoadedFactory> modules;
    std::lock_guard<std::mutex> lock(mutex);
    auto found = modules.find(binary);
    if (found == modules.end()) {
        LoadedFactory loaded = load_factory_uncached(binary);
        if (loaded.factory == nullptr) {
            return loaded;
        }
        found = modules.emplace(binary, loaded).first;
    }
    LoadedFactory shared = found->second;
    shared.factory->addRef();
    return shared;
}

LoadedFactory load_factory_uncached(const std::string& binary) {
    LoadedFactory loaded;
    loaded.library = dlopen(binary.c_str(), RTLD_NOW | RTLD_LOCAL);
    if (loaded.library == nullptr) {
        loaded.library = dlopen(binary.c_str(), RTLD_NOW | RTLD_GLOBAL);
    }
    if (loaded.library == nullptr) {
        return loaded;
    }
    // macOS VST3 modules get their own CFBundleRef in bundleEntry (they find their
    // resources and set up their globals from it; Waves crashes in GetPluginFactory with
    // NULL). The bundle is <bundle>/Contents/MacOS/<binary>. It stays loaded, like the module.
    using Entry = bool (*)(void*);
    auto entry = reinterpret_cast<Entry>(dlsym(loaded.library, "bundleEntry"));
    if (entry != nullptr) {
        const std::string bundle_path = std::filesystem::path(binary).parent_path().parent_path().parent_path().string();
        CFURLRef url = CFURLCreateFromFileSystemRepresentation(
            kCFAllocatorDefault, reinterpret_cast<const UInt8*>(bundle_path.c_str()), static_cast<CFIndex>(bundle_path.size()), true);
        CFBundleRef bundle = url != nullptr ? CFBundleCreate(kCFAllocatorDefault, url) : nullptr;
        if (url != nullptr) {
            CFRelease(url);
        }
        if (!entry(bundle)) {
            dlclose(loaded.library);
            loaded.library = nullptr;
            return loaded;
        }
    } else if (auto module_entry = reinterpret_cast<Entry>(dlsym(loaded.library, "ModuleEntry"))) {
        module_entry(loaded.library);
    }
    using FactoryFn = Steinberg::IPluginFactory* (*)();
    auto get_factory = reinterpret_cast<FactoryFn>(dlsym(loaded.library, "GetPluginFactory"));
    if (get_factory == nullptr) {
        dlclose(loaded.library);
        loaded.library = nullptr;
        return loaded;
    }
    loaded.factory = get_factory();
    if (loaded.factory == nullptr) {
        dlclose(loaded.library);
        loaded.library = nullptr;
    }
    return loaded;
}

// Class id as 32 uppercase hex digits, the form moduleinfo.json uses.
std::string cid_hex(const Steinberg::TUID cid) {
    static const char digits[] = "0123456789ABCDEF";
    std::string text;
    for (int i = 0; i < 16; ++i) {
        const auto byte = static_cast<unsigned char>(cid[i]);
        text += digits[byte >> 4];
        text += digits[byte & 15];
    }
    return text;
}

// "vst3:<bundle>#<cid>" -> bundle and cid (empty when absent: the first effect class).
void split_vst3_id(const char* id, std::string& bundle, std::string& cid) {
    std::string text = id + 5;
    const size_t hash = text.rfind('#');
    if (hash != std::string::npos && text.size() - hash - 1 == 32) {
        cid = text.substr(hash + 1);
        bundle = text.substr(0, hash);
    } else {
        bundle = text;
        cid.clear();
    }
}

bool collect_vst3_bundle(const std::filesystem::path& bundle, std::vector<Catalog>& out) {
    if (skipped_name(bundle.filename().string())) {
        return false;
    }
    const std::string binary = vst3_binary(bundle);
    if (binary.empty()) {
        return false;
    }
    LoadedFactory loaded = load_factory(binary);
    if (loaded.factory == nullptr) {
        return false;
    }
    bool stored = false;
    // The factory's vendor; a class's own vendor (PClassInfo2) wins when it has one.
    char factory_vendor[64] = "";
    Steinberg::PFactoryInfo factory_info{};
    if (loaded.factory->getFactoryInfo(&factory_info) == Steinberg::kResultOk) {
        copy_cstr(factory_vendor, sizeof factory_vendor, factory_info.vendor);
    }
    Steinberg::IPluginFactory2* factory2 = nullptr;
    loaded.factory->queryInterface(Steinberg::IPluginFactory2::iid, reinterpret_cast<void**>(&factory2));
    const Steinberg::int32 count = loaded.factory->countClasses();
    const bool debug = std::getenv("AG_SCAN_DEBUG") != nullptr;
    if (debug) {
        std::fprintf(stderr, "%s: %d classes\n", bundle.string().c_str(), static_cast<int>(count));
    }
    for (Steinberg::int32 index = 0; index < count; ++index) {
        Steinberg::PClassInfo info{};
        if (loaded.factory->getClassInfo(index, &info) != Steinberg::kResultOk) {
            continue;
        }
        if (debug) {
            std::fprintf(stderr, "  class %d [%s] %s\n", static_cast<int>(index), info.category, info.name);
        }
        if (std::strcmp(info.category, kVstAudioEffectClass) != 0) {
            continue;
        }
        bool instrument = false;
        char vendor[64] = "";
        copy_cstr(vendor, sizeof vendor, factory_vendor);
        if (factory2 != nullptr) {
            Steinberg::PClassInfo2 info2{};
            if (factory2->getClassInfo2(index, &info2) == Steinberg::kResultOk) {
                instrument = std::strstr(info2.subCategories, "Instrument") != nullptr;
                if (info2.vendor[0] != 0) {
                    copy_cstr(vendor, sizeof vendor, info2.vendor);
                }
            }
        }
        Catalog item{};
        copy_cstr(item.name, sizeof item.name, info.name);
        copy_cstr(item.company, sizeof item.company, vendor);
        // Every effect class of the bundle, told apart by its class id (a bundle may hold several).
        const std::string id = std::string("vst3:") + bundle.string() + "#" + cid_hex(info.cid);
        if (id.size() >= sizeof item.id) {
            continue;
        }
        copy_cstr(item.id, sizeof item.id, id.c_str());
        copy_cstr(item.format, sizeof item.format, "VST3");
        item.is_instrument = instrument ? 1 : 0;
        out.push_back(item);
        stored = true;
    }
    if (factory2 != nullptr) {
        factory2->release();
    }
    loaded.factory->release();
    // Keep the module mapped. Some plug-ins crash inside dlclose.
    return stored;
}

Vst3Plugin* open_vst3(const char* id, float sample_rate, int max_block, int channels) {
    if (id == nullptr || std::strncmp(id, "vst3:", 5) != 0) {
        return nullptr;
    }
    std::string bundle_text, wanted_cid;
    split_vst3_id(id, bundle_text, wanted_cid);
    const std::filesystem::path bundle = bundle_text;
    const std::string binary = vst3_binary(bundle);
    if (binary.empty()) {
        return nullptr;
    }
    auto* self = new Vst3Plugin();
    self->host = new HostApp();
    self->host->inbox = &self->inbox;
    LoadedFactory loaded = load_factory(binary);
    self->library = loaded.library;
    self->factory = loaded.factory;
    if (self->factory == nullptr) {
        delete self;
        return nullptr;
    }
    Steinberg::FUnknown* host_unknown = static_cast<Steinberg::Vst::IHostApplication*>(self->host);
    Steinberg::IPluginFactory3* factory3 = nullptr;
    if (self->factory->queryInterface(Steinberg::IPluginFactory3::iid, reinterpret_cast<void**>(&factory3)) == Steinberg::kResultOk && factory3 != nullptr) {
        factory3->setHostContext(host_unknown);
        factory3->release();
    }

    Steinberg::TUID cid{};
    bool found = false;
    const Steinberg::int32 count = self->factory->countClasses();
    for (Steinberg::int32 index = 0; index < count; ++index) {
        Steinberg::PClassInfo info{};
        if (self->factory->getClassInfo(index, &info) != Steinberg::kResultOk) {
            continue;
        }
        if (std::strcmp(info.category, kVstAudioEffectClass) != 0) {
            continue;
        }
        if (!wanted_cid.empty() && cid_hex(info.cid) != wanted_cid) {
            continue;
        }
        std::memcpy(cid, info.cid, sizeof cid);
        found = true;
        break;
    }
    if (!found || self->factory->createInstance(cid, Steinberg::Vst::IComponent::iid, reinterpret_cast<void**>(&self->component)) != Steinberg::kResultOk || self->component == nullptr) {
        delete self;
        return nullptr;
    }
    if (self->component->initialize(host_unknown) != Steinberg::kResultOk) {
        delete self;
        return nullptr;
    }
    if (self->component->queryInterface(Steinberg::Vst::IAudioProcessor::iid, reinterpret_cast<void**>(&self->processor)) != Steinberg::kResultOk || self->processor == nullptr) {
        delete self;
        return nullptr;
    }
    if (self->component->queryInterface(Steinberg::Vst::IEditController::iid, reinterpret_cast<void**>(&self->controller)) != Steinberg::kResultOk) {
        self->controller = nullptr;
    }
    if (self->controller == nullptr) {
        Steinberg::TUID controller_id{};
        if (self->component->getControllerClassId(controller_id) == Steinberg::kResultOk) {
            if (self->factory->createInstance(controller_id, Steinberg::Vst::IEditController::iid, reinterpret_cast<void**>(&self->controller)) == Steinberg::kResultOk && self->controller != nullptr) {
                self->separate_controller = true;
                if (self->controller->initialize(host_unknown) != Steinberg::kResultOk) {
                    delete self;
                    return nullptr;
                }
            }
        }
    }
    if (self->controller != nullptr) {
        self->controller->setComponentHandler(static_cast<Steinberg::Vst::IComponentHandler*>(self->host));
        self->controller2 = nullptr;
        if (self->controller->queryInterface(Steinberg::Vst::IEditControllerHostEditing::iid, reinterpret_cast<void**>(&self->controller2)) != Steinberg::kResultOk) {
            self->controller2 = nullptr;
        }
        if (self->separate_controller) {
            self->component->queryInterface(Steinberg::Vst::IConnectionPoint::iid, reinterpret_cast<void**>(&self->component_point));
            self->controller->queryInterface(Steinberg::Vst::IConnectionPoint::iid, reinterpret_cast<void**>(&self->controller_point));
            if (self->component_point != nullptr && self->controller_point != nullptr) {
                self->component_point->connect(self->controller_point);
                self->controller_point->connect(self->component_point);
            }
        }
        const Steinberg::int32 param_count = self->controller->getParameterCount();
        for (Steinberg::int32 index = 0; index < param_count; ++index) {
            Steinberg::Vst::ParameterInfo info{};
            if (self->controller->getParameterInfo(index, info) != Steinberg::kResultOk) {
                continue;
            }
            if ((info.flags & Steinberg::Vst::ParameterInfo::kIsReadOnly) != 0) {
                continue;
            }
            if ((info.flags & Steinberg::Vst::ParameterInfo::kIsHidden) != 0) {
                continue;
            }
            Vst3Param param;
            param.id = info.id;
            char title[128];
            utf16_to_utf8(info.title, title, sizeof title);
            param.name = title[0] != 0 ? title : "Parameter";
            param.current = self->controller->getParamNormalized(info.id);
            param.automatable = (info.flags & Steinberg::Vst::ParameterInfo::kCanAutomate) != 0;
            self->params.push_back(param);
        }
        self->changes.queues.resize(std::max<size_t>(256, self->params.size()));
        Steinberg::Vst::IMidiMapping* mapping = nullptr;
        if (self->controller->queryInterface(Steinberg::Vst::IMidiMapping::iid, reinterpret_cast<void**>(&mapping)) == Steinberg::kResultOk && mapping != nullptr) {
            self->midi_map.assign(16 * 130, Steinberg::Vst::kNoParamId);
            for (int channel = 0; channel < 16; ++channel) {
                for (int number = 0; number < 130; ++number) {
                    Steinberg::Vst::ParamID assigned = Steinberg::Vst::kNoParamId;
                    if (mapping->getMidiControllerAssignment(0, static_cast<Steinberg::int16>(channel), static_cast<Steinberg::Vst::CtrlNumber>(number), assigned) == Steinberg::kResultTrue) {
                        self->midi_map[static_cast<size_t>(channel * 130 + number)] = assigned;
                    }
                }
            }
            mapping->release();
        }
    }

    self->max_block = std::max(1, max_block);
    self->channels = std::clamp(channels, 1, 2);
    // Negotiate every audio bus, as JUCE does: the main buses get our layout, the others
    // (sidechains, extra outputs) keep the plug-in's own. The count passed must equal the
    // plug-in's bus count, or the call is rejected and the plug-in keeps a layout we do not feed.
    using Steinberg::Vst::SpeakerArrangement;
    const SpeakerArrangement main_layout = self->channels == 1 ? Steinberg::Vst::SpeakerArr::kMono : Steinberg::Vst::SpeakerArr::kStereo;
    const Steinberg::int32 inputs = self->component->getBusCount(Steinberg::Vst::kAudio, Steinberg::Vst::kInput);
    const Steinberg::int32 outputs = self->component->getBusCount(Steinberg::Vst::kAudio, Steinberg::Vst::kOutput);
    auto layouts = [&](Steinberg::Vst::BusDirection direction, Steinberg::int32 count) {
        std::vector<SpeakerArrangement> result;
        for (Steinberg::int32 bus = 0; bus < count; ++bus) {
            SpeakerArrangement layout = 0;
            self->processor->getBusArrangement(direction, bus, layout);
            result.push_back(bus == 0 ? main_layout : layout);
        }
        return result;
    };
    std::vector<SpeakerArrangement> in_layouts = layouts(Steinberg::Vst::kInput, inputs);
    std::vector<SpeakerArrangement> out_layouts = layouts(Steinberg::Vst::kOutput, outputs);
    const bool debug = std::getenv("AG_VST3_DEBUG") != nullptr;
    auto prepare_buses = [&](Steinberg::Vst::BusDirection direction, Steinberg::int32 count,
                             std::vector<Vst3BusBuffers>& storage, std::vector<Steinberg::Vst::AudioBusBuffers>& buses) {
        storage.resize(static_cast<size_t>(count));
        buses.resize(static_cast<size_t>(count));
        for (Steinberg::int32 bus = 0; bus < count; ++bus) {
            Steinberg::Vst::BusInfo info{};
            self->component->getBusInfo(Steinberg::Vst::kAudio, direction, bus, info);
            SpeakerArrangement layout = 0;
            self->processor->getBusArrangement(direction, bus, layout);
            int width = Steinberg::Vst::SpeakerArr::getChannelCount(layout);
            if (width <= 0) width = std::max<Steinberg::int32>(0, info.channelCount);
            const bool active = bus == 0 || (info.flags & Steinberg::Vst::BusInfo::kDefaultActive) != 0;
            self->component->activateBus(Steinberg::Vst::kAudio, direction, bus, active ? 1 : 0);
            Vst3BusBuffers& buffers = storage[static_cast<size_t>(bus)];
            buffers.channels.assign(static_cast<size_t>(width), std::vector<float>(static_cast<size_t>(self->max_block), 0.0f));
            buffers.pointers.clear();
            for (auto& channel : buffers.channels) buffers.pointers.push_back(channel.data());
            Steinberg::Vst::AudioBusBuffers& out = buses[static_cast<size_t>(bus)];
            out = Steinberg::Vst::AudioBusBuffers{};
            out.numChannels = width;
            out.channelBuffers32 = buffers.pointers.empty() ? nullptr : buffers.pointers.data();
            if (debug) {
                char name[128];
                utf16_to_utf8(info.name, name, sizeof name);
                std::fprintf(stderr, "og-server: vst3 %s bus %d '%s' type=%d channels=%d active=%d\n",
                             direction == Steinberg::Vst::kInput ? "input" : "output", bus, name, info.busType, width, active ? 1 : 0);
            }
        }
    };
    Steinberg::Vst::ProcessSetup setup{};
    setup.processMode = Steinberg::Vst::kRealtime;
    setup.symbolicSampleSize = Steinberg::Vst::kSample32;
    setup.maxSamplesPerBlock = self->max_block;
    setup.sampleRate = sample_rate;
    if (self->processor->setupProcessing(setup) != Steinberg::kResultOk) {
        delete self;
        return nullptr;
    }
    // Same order as JUCE: setupProcessing, setBusArrangements, activateBus, setActive.
    SpeakerArrangement none = 0;   // some plug-ins crash on a null array, even with a count of 0
    const Steinberg::tresult arranged = self->processor->setBusArrangements(
        in_layouts.empty() ? &none : in_layouts.data(), inputs,
        out_layouts.empty() ? &none : out_layouts.data(), outputs);
    if (debug) std::fprintf(stderr, "og-server: vst3 setBusArrangements -> %d\n", static_cast<int>(arranged));
    prepare_buses(Steinberg::Vst::kInput, inputs, self->in_bus_buffers, self->in_buses);
    prepare_buses(Steinberg::Vst::kOutput, outputs, self->out_bus_buffers, self->out_buses);
    for (Steinberg::int32 bus = 0; bus < self->component->getBusCount(Steinberg::Vst::kEvent, Steinberg::Vst::kInput); ++bus) {
        self->component->activateBus(Steinberg::Vst::kEvent, Steinberg::Vst::kInput, bus, bus == 0 ? 1 : 0);
    }
    self->context = Steinberg::Vst::ProcessContext{};
    self->context.sampleRate = sample_rate;
    self->context.tempo = 120.0;
    self->context.timeSigNumerator = 4;
    self->context.timeSigDenominator = 4;
    self->context.state = Steinberg::Vst::ProcessContext::kPlaying | Steinberg::Vst::ProcessContext::kTempoValid |
                          Steinberg::Vst::ProcessContext::kTimeSigValid | Steinberg::Vst::ProcessContext::kContTimeValid |
                          Steinberg::Vst::ProcessContext::kProjectTimeMusicValid;
    if (self->component->setActive(1) != Steinberg::kResultOk) {
        delete self;
        return nullptr;
    }
    self->processor->setProcessing(1);
    self->latency = static_cast<int>(self->processor->getLatencySamples());
    self->scratch_in.assign(static_cast<size_t>(self->channels), std::vector<float>(static_cast<size_t>(self->max_block), 0.0f));
    self->scratch_out.assign(static_cast<size_t>(self->channels), std::vector<float>(static_cast<size_t>(self->max_block), 0.0f));
    return self;
}

void process_vst3(Vst3Plugin* self, float** audio, int channels, int frames) {
    frames = std::max(0, std::min(frames, self->max_block));
    const int count = std::max(0, std::min(channels, self->channels));
    if (count == 0 || self->out_buses.empty()) return;
    // Main input: our channels (a mono source feeds every channel of a wider bus).
    if (!self->in_buses.empty()) {
        Vst3BusBuffers& main_in = self->in_bus_buffers[0];
        for (size_t channel = 0; channel < main_in.channels.size(); ++channel) {
            const float* source = audio[std::min<int>(static_cast<int>(channel), count - 1)];
            std::memcpy(main_in.channels[channel].data(), source, static_cast<size_t>(frames) * sizeof(float));
        }
        for (size_t bus = 1; bus < self->in_bus_buffers.size(); ++bus) {   // sidechains hear silence
            for (auto& channel : self->in_bus_buffers[bus].channels) std::fill(channel.begin(), channel.begin() + frames, 0.0f);
        }
        for (auto& bus : self->in_buses) bus.silenceFlags = 0;
    }
    for (size_t bus = 0; bus < self->out_bus_buffers.size(); ++bus) {
        for (auto& channel : self->out_bus_buffers[bus].channels) std::fill(channel.begin(), channel.begin() + frames, 0.0f);
        self->out_buses[bus].silenceFlags = 0;
    }
    Steinberg::Vst::ProcessData data{};
    data.processMode = Steinberg::Vst::kRealtime;
    data.symbolicSampleSize = Steinberg::Vst::kSample32;
    data.numSamples = frames;
    data.numInputs = static_cast<Steinberg::int32>(self->in_buses.size());
    data.numOutputs = static_cast<Steinberg::int32>(self->out_buses.size());
    data.inputs = self->in_buses.empty() ? nullptr : self->in_buses.data();
    data.outputs = self->out_buses.data();
    self->changes.take(self->inbox);
    self->input_events.count = 0;
    for (int index = 0; index < self->midi.count; ++index) {
        const uint8_t* m = self->midi.data[index];
        const int kind = m[0] & 0xF0;
        const int channel = m[0] & 0x0F;
        Steinberg::Vst::Event event{};
        if (kind == 0x90 && m[2] > 0) {
            event.type = Steinberg::Vst::Event::kNoteOnEvent;
            event.noteOn.channel = static_cast<Steinberg::int16>(channel);
            event.noteOn.pitch = static_cast<Steinberg::int16>(m[1] & 0x7F);
            event.noteOn.velocity = static_cast<float>(m[2]) / 127.0f;
            event.noteOn.noteId = -1;
        } else if (kind == 0x80 || kind == 0x90) {
            event.type = Steinberg::Vst::Event::kNoteOffEvent;
            event.noteOff.channel = static_cast<Steinberg::int16>(channel);
            event.noteOff.pitch = static_cast<Steinberg::int16>(m[1] & 0x7F);
            event.noteOff.velocity = static_cast<float>(m[2]) / 127.0f;
            event.noteOff.noteId = -1;
        } else if (kind == 0xA0) {
            event.type = Steinberg::Vst::Event::kPolyPressureEvent;
            event.polyPressure.channel = static_cast<Steinberg::int16>(channel);
            event.polyPressure.pitch = static_cast<Steinberg::int16>(m[1] & 0x7F);
            event.polyPressure.pressure = static_cast<float>(m[2]) / 127.0f;
            event.polyPressure.noteId = -1;
        } else {
            if (!self->midi_map.empty() && (kind == 0xB0 || kind == 0xD0 || kind == 0xE0)) {
                const int number = kind == 0xB0 ? (m[1] & 0x7F) : kind == 0xD0 ? 128 : 129;
                const double value = kind == 0xB0 ? m[2] / 127.0 : kind == 0xD0 ? m[1] / 127.0 : (((m[2] & 0x7F) << 7) | (m[1] & 0x7F)) / 16383.0;
                const Steinberg::Vst::ParamID id = self->midi_map[static_cast<size_t>(channel * 130 + number)];
                if (id != Steinberg::Vst::kNoParamId) self->changes.set(id, value);
            }
            continue;
        }
        self->input_events.events[static_cast<size_t>(self->input_events.count++)] = event;
    }
    self->midi.count = 0;
    data.inputParameterChanges = &self->changes;
    data.outputParameterChanges = &self->output_changes;
    data.inputEvents = &self->input_events;
    data.outputEvents = &self->output_events;
    Steinberg::Vst::ProcessContext& context = self->context;
    if (!self->transport_from_host) {
        context.projectTimeMusic = static_cast<double>(context.projectTimeSamples) / context.sampleRate * context.tempo / 60.0;
    }
    data.processContext = &context;
    self->processor->process(data);
    if (!self->transport_from_host) context.projectTimeSamples += frames;
    context.continousTimeSamples += frames;
    const Vst3BusBuffers& main_out = self->out_bus_buffers[0];
    for (int channel = 0; channel < count; ++channel) {
        if (main_out.channels.empty()) {
            std::fill(audio[channel], audio[channel] + frames, 0.0f);
        } else {
            const auto& source = main_out.channels[std::min<size_t>(static_cast<size_t>(channel), main_out.channels.size() - 1)];
            std::memcpy(audio[channel], source.data(), static_cast<size_t>(frames) * sizeof(float));
        }
    }
}

#include "clap/clap.h"

// --- CLAP -----------------------------------------------------------------------

struct ClapParam {
    clap_id id = 0;
    std::string name;
    float minimum = 0.0f;
    float maximum = 1.0f;
    float current = 0.0f;
    bool automatable = false;
};

union ClapAnyEvent {
    clap_event_header_t header;
    clap_event_param_value_t param;
    clap_event_note_t note;
    clap_event_midi_t midi;
};

struct ClapPlugin {
    void* library = nullptr;
    const clap_plugin_entry* entry = nullptr;
    const clap_plugin_factory* factory = nullptr;
    const clap_plugin* plugin = nullptr;
    const clap_plugin_params* params = nullptr;
    const clap_plugin_gui* gui = nullptr;
    clap_host* host = nullptr;          // per instance, so host callbacks know the plugin
    ParamInbox inbox;                   // host-set values, delivered as events in process()
    std::vector<ClapAnyEvent> events = std::vector<ClapAnyEvent>(256 + MidiQueue::kCapacity);
    uint32_t event_count = 0;
    MidiQueue midi;
    bool midi_dialect = true;           // false: the plug-in wants CLAP note events
    Transport transport;
    void* editor_parent = nullptr;      // NSView of the open editor, main thread only
    int latency = 0;
    std::vector<ClapParam> param_list;

    void close_editor() {
        if (gui != nullptr && editor_parent != nullptr) {
            gui->hide(plugin);
            gui->destroy(plugin);
        }
        editor_parent = nullptr;
    }

    ~ClapPlugin() {
        close_editor();
        if (plugin != nullptr) {
            plugin->deactivate(plugin);
            plugin->destroy(plugin);
            plugin = nullptr;
        }
        // The module stays loaded and initialised (load_clap_module): no deinit, no dlclose.
        entry = nullptr;
        delete host;
        host = nullptr;
        library = nullptr;
    }
};

// CLAP modules, like VST3 ones (load_factory): dlopen and entry->init once per module,
// kept for the life of the server. Returns the factory, or nullptr.
struct ClapModule {
    void* library = nullptr;
    const clap_plugin_entry* entry = nullptr;
    const clap_plugin_factory* factory = nullptr;
};

ClapModule load_clap_module(const std::string& binary) {
    static std::mutex mutex;
    static std::map<std::string, ClapModule> modules;
    std::lock_guard<std::mutex> lock(mutex);
    auto found = modules.find(binary);
    if (found != modules.end()) {
        return found->second;
    }
    ClapModule module;
    void* lib = dlopen(binary.c_str(), RTLD_NOW | RTLD_LOCAL);
    if (lib == nullptr) {
        lib = dlopen(binary.c_str(), RTLD_NOW | RTLD_GLOBAL);
    }
    if (lib == nullptr) {
        return module;
    }
    auto* entry = static_cast<const clap_plugin_entry*>(dlsym(lib, "clap_entry"));
    if (entry == nullptr || !entry->init(binary.c_str())) {
        dlclose(lib);
        return module;
    }
    auto* factory = static_cast<const clap_plugin_factory*>(entry->get_factory(CLAP_PLUGIN_FACTORY_ID));
    if (factory == nullptr) {
        if (entry->deinit != nullptr) entry->deinit();
        dlclose(lib);
        return module;
    }
    module.library = lib;
    module.entry = entry;
    module.factory = factory;
    modules.emplace(binary, module);
    return module;
}

static void clap_host_cb_request_restart(const clap_host*) {}
static void clap_host_cb_request_process(const clap_host*) {}
static void clap_host_cb_request_callback(const clap_host*) {}
static void clap_gui_resize_hints_changed(const clap_host*) {}
static bool clap_gui_request_resize(const clap_host* host, uint32_t width, uint32_t height) {
    auto* self = host != nullptr ? static_cast<ClapPlugin*>(host->host_data) : nullptr;
    if (self == nullptr || self->editor_parent == nullptr) {
        return false;
    }
    ag_ui_view_resized(self->editor_parent, static_cast<int>(width), static_cast<int>(height));
    if (self->gui != nullptr) {
        self->gui->set_size(self->plugin, width, height);
    }
    return true;
}
static bool clap_gui_request_show(const clap_host*) { return true; }
static bool clap_gui_request_hide(const clap_host*) { return true; }
static void clap_gui_closed(const clap_host*, bool) {}
static const clap_host_gui g_ag_clap_host_gui = {
    clap_gui_resize_hints_changed, clap_gui_request_resize, clap_gui_request_show, clap_gui_request_hide, clap_gui_closed,
};
static const void* clap_host_cb_get_extension(const clap_host*, const char* id) {
    if (id != nullptr && std::strcmp(id, CLAP_EXT_GUI) == 0) {
        return &g_ag_clap_host_gui;
    }
    return nullptr;
}

static clap_host g_ag_clap_host = {
    CLAP_VERSION,
    nullptr,
    "AudioGridder",
    "OpenGrid",
    "https://audiogridder.com",
    "0.3.0-alpha",
    clap_host_cb_get_extension,
    clap_host_cb_request_restart,
    clap_host_cb_request_process,
    clap_host_cb_request_callback,
};

static uint32_t clap_in_ev_size(const clap_input_events* list) {
    auto* self = list != nullptr ? static_cast<const ClapPlugin*>(list->ctx) : nullptr;
    return self != nullptr ? self->event_count : 0;
}
static const clap_event_header* clap_in_ev_get(const clap_input_events* list, uint32_t index) {
    auto* self = list != nullptr ? static_cast<const ClapPlugin*>(list->ctx) : nullptr;
    if (self == nullptr || index >= self->event_count) return nullptr;
    return &self->events[index].header;
}
static bool clap_out_ev_push(const clap_output_events*, const clap_event_header*) { return true; }

std::string clap_binary(const std::filesystem::path& bundle) {
    const std::filesystem::path macos = bundle / "Contents" / "MacOS";
    if (!std::filesystem::is_directory(macos)) {
        return {};
    }
    for (const auto& entry : std::filesystem::directory_iterator(macos)) {
        if (entry.is_regular_file()) {
            return entry.path().string();
        }
    }
    return {};
}

bool collect_clap_bundle(const std::filesystem::path& bundle, std::vector<Catalog>& out) {
    if (skipped_name(bundle.filename().string())) {
        return false;
    }
    const std::string binary = clap_binary(bundle);
    if (binary.empty()) {
        return false;
    }
    const ClapModule module = load_clap_module(binary);
    const clap_plugin_factory* factory = module.factory;
    if (factory == nullptr) {
        return false;
    }
    const uint32_t count = factory->get_plugin_count(factory);
    bool stored = false;
    for (uint32_t i = 0; i < count; ++i) {
        const clap_plugin_descriptor* desc = factory->get_plugin_descriptor(factory, i);
        if (desc == nullptr) {
            continue;
        }
        Catalog item{};
        copy_cstr(item.name, sizeof item.name, desc->name);
        copy_cstr(item.company, sizeof item.company, desc->vendor != nullptr ? desc->vendor : "CLAP");
        const std::string id = std::string("clap:") + bundle.string() + "#" + (desc->id != nullptr ? desc->id : "");
        if (id.size() >= sizeof item.id) {
            continue;
        }
        copy_cstr(item.id, sizeof item.id, id.c_str());
        copy_cstr(item.format, sizeof item.format, "CLAP");
        item.is_instrument = 0;
        if (desc->features != nullptr) {
            for (const char* const* f = desc->features; *f != nullptr; ++f) {
                if (std::strstr(*f, "instrument") != nullptr) {
                    item.is_instrument = 1;
                    break;
                }
            }
        }
        out.push_back(item);
        stored = true;
    }
    return stored;
}

ClapPlugin* open_clap(const char* id, float sample_rate, int max_block, int channels) {
    if (id == nullptr || std::strncmp(id, "clap:", 5) != 0) {
        return nullptr;
    }
    std::string id_str = id + 5;
    size_t hash_pos = id_str.find('#');
    std::string bundle_str = (hash_pos != std::string::npos) ? id_str.substr(0, hash_pos) : id_str;
    std::string plugin_id = (hash_pos != std::string::npos) ? id_str.substr(hash_pos + 1) : "";

    std::filesystem::path bundle(bundle_str);
    const std::string binary = clap_binary(bundle);
    if (binary.empty()) {
        return nullptr;
    }
    const ClapModule module = load_clap_module(binary);
    void* lib = module.library;
    const clap_plugin_entry* entry = module.entry;
    const clap_plugin_factory* factory = module.factory;
    if (factory == nullptr) {
        return nullptr;
    }

    auto* host = new clap_host(g_ag_clap_host);
    const clap_plugin* plugin = nullptr;
    if (!plugin_id.empty()) {
        plugin = factory->create_plugin(factory, host, plugin_id.c_str());
    } else {
        const uint32_t count = factory->get_plugin_count(factory);
        if (count > 0) {
            const clap_plugin_descriptor* desc = factory->get_plugin_descriptor(factory, 0);
            if (desc != nullptr) {
                plugin = factory->create_plugin(factory, host, desc->id);
            }
        }
    }
    if (plugin == nullptr || !plugin->init(plugin)) {
        if (plugin != nullptr) {
            plugin->destroy(plugin);
        }
        delete host;
        return nullptr;   // the module stays loaded (load_clap_module)
    }

    auto* self = new ClapPlugin();
    self->host = host;
    host->host_data = self;
    self->library = lib;
    self->entry = entry;
    self->factory = factory;
    self->plugin = plugin;
    self->params = static_cast<const clap_plugin_params*>(plugin->get_extension(plugin, CLAP_EXT_PARAMS));
    self->gui = static_cast<const clap_plugin_gui*>(plugin->get_extension(plugin, CLAP_EXT_GUI));
    if (self->params != nullptr) {
        uint32_t count = self->params->count(plugin);
        for (uint32_t i = 0; i < count; ++i) {
            clap_param_info info{};
            if (self->params->get_info(plugin, i, &info)) {
                ClapParam p{};
                p.id = info.id;
                p.name = info.name;
                p.minimum = static_cast<float>(info.min_value);
                p.maximum = static_cast<float>(info.max_value);
                double cur = 0;
                self->params->get_value(plugin, info.id, &cur);
                p.current = static_cast<float>(cur);
                p.automatable = (info.flags & CLAP_PARAM_IS_AUTOMATABLE) != 0 &&
                                (info.flags & (CLAP_PARAM_IS_READONLY | CLAP_PARAM_IS_HIDDEN)) == 0;
                self->param_list.push_back(p);
            }
        }
    }
    if (const auto* lat_ext = static_cast<const clap_plugin_latency*>(plugin->get_extension(plugin, CLAP_EXT_LATENCY))) {
        self->latency = static_cast<int>(lat_ext->get(plugin));
    }
    self->events.resize(std::max<size_t>(256, self->param_list.size()) + MidiQueue::kCapacity);
    if (const auto* notes = static_cast<const clap_plugin_note_ports_t*>(plugin->get_extension(plugin, CLAP_EXT_NOTE_PORTS))) {
        clap_note_port_info_t port{};
        if (notes->count(plugin, true) > 0 && notes->get(plugin, 0, true, &port)) {
            self->midi_dialect = (port.supported_dialects & CLAP_NOTE_DIALECT_MIDI) != 0;
        }
    }
    plugin->activate(plugin, sample_rate, 1, max_block);
    plugin->start_processing(plugin);
    return self;
}

void process_clap(ClapPlugin* self, float** audio, int channels, int frames) {
    if (self == nullptr || self->plugin == nullptr || audio == nullptr || channels <= 0 || frames <= 0) {
        return;
    }
    channels = std::min(channels, 2);
    float* channel_ptrs[2] = { audio[0], channels > 1 ? audio[1] : audio[0] };
    clap_audio_buffer in_buf = { channel_ptrs, nullptr, static_cast<uint32_t>(channels), 0, 0 };
    clap_audio_buffer out_buf = { channel_ptrs, nullptr, static_cast<uint32_t>(channels), 0, 0 };

    // Values set by the host since the last block, then MIDI, all at sample 0.
    self->event_count = 0;
    if (self->inbox.mutex.try_lock()) {
        for (const auto& item : self->inbox.items) {
            if (self->event_count + MidiQueue::kCapacity >= self->events.size()) break;
            ClapAnyEvent& any = self->events[self->event_count++];
            any = {};
            clap_event_param_value& event = any.param;
            event.header.size = sizeof(clap_event_param_value);
            event.header.space_id = CLAP_CORE_EVENT_SPACE_ID;
            event.header.type = CLAP_EVENT_PARAM_VALUE;
            event.param_id = item.first;
            event.note_id = -1;
            event.port_index = -1;
            event.channel = -1;
            event.key = -1;
            event.value = item.second;
        }
        self->inbox.items.clear();
        self->inbox.mutex.unlock();
    }
    for (int index = 0; index < self->midi.count && self->event_count < self->events.size(); ++index) {
        const uint8_t* m = self->midi.data[index];
        const int kind = m[0] & 0xF0;
        ClapAnyEvent& any = self->events[self->event_count++];
        any = {};
        any.header.space_id = CLAP_CORE_EVENT_SPACE_ID;
        if (!self->midi_dialect && (kind == 0x90 || kind == 0x80)) {
            any.header.size = sizeof(clap_event_note_t);
            any.header.type = kind == 0x90 && m[2] > 0 ? CLAP_EVENT_NOTE_ON : CLAP_EVENT_NOTE_OFF;
            any.note.note_id = -1;
            any.note.port_index = 0;
            any.note.channel = static_cast<int16_t>(m[0] & 0x0F);
            any.note.key = static_cast<int16_t>(m[1] & 0x7F);
            any.note.velocity = m[2] / 127.0;
        } else {
            any.header.size = sizeof(clap_event_midi_t);
            any.header.type = CLAP_EVENT_MIDI;
            any.midi.port_index = 0;
            std::memcpy(any.midi.data, m, 3);
        }
    }
    self->midi.count = 0;
    clap_input_events in_ev = { self, clap_in_ev_size, clap_in_ev_get };
    clap_output_events out_ev = { nullptr, clap_out_ev_push };

    clap_process process_data{};
    process_data.steady_time = 0;
    process_data.frames_count = static_cast<uint32_t>(frames);
    clap_event_transport_t transport{};
    if (self->transport.valid) {
        const Transport& t = self->transport;
        transport.header.size = sizeof(transport);
        transport.header.space_id = CLAP_CORE_EVENT_SPACE_ID;
        transport.header.type = CLAP_EVENT_TRANSPORT;
        transport.flags = CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_HAS_TIME_SIGNATURE |
                          (t.playing ? CLAP_TRANSPORT_IS_PLAYING : 0);
        transport.tempo = t.bpm;
        transport.song_pos_beats = static_cast<clap_beattime>(std::llround(t.ppq * CLAP_BEATTIME_FACTOR));
        const double per_bar = std::max(1, t.numerator) * 4.0 / std::max(1, t.denominator);
        const double bar = std::floor(t.ppq / per_bar);
        transport.bar_start = static_cast<clap_beattime>(std::llround(bar * per_bar * CLAP_BEATTIME_FACTOR));
        transport.bar_number = static_cast<int32_t>(bar);
        transport.tsig_num = static_cast<uint16_t>(t.numerator);
        transport.tsig_denom = static_cast<uint16_t>(t.denominator);
    }
    process_data.transport = self->transport.valid ? &transport : nullptr;
    process_data.audio_inputs = &in_buf;
    process_data.audio_outputs = &out_buf;
    process_data.audio_inputs_count = 1;
    process_data.audio_outputs_count = 1;
    process_data.in_events = &in_ev;
    process_data.out_events = &out_ev;

    self->plugin->process(self->plugin, &process_data);
}

enum class Kind { None, Lv2, Vst3, Clap };

struct Instance {
    Kind kind = Kind::None;
    Lv2Plugin* lv2 = nullptr;
    Vst3Plugin* vst3 = nullptr;
    ClapPlugin* clap = nullptr;
};

std::mutex& gate() {
    static std::mutex mutex;
    return mutex;
}

std::vector<Catalog>& catalog_cache() {
    static std::vector<Catalog> items;
    return items;
}

bool& catalog_ready() {
    static bool ready = false;
    return ready;
}

}  // namespace

struct AgNative;

extern "C" {

struct AgCatalogItem {
    char name[128];
    char company[128];
    char id[768];
    char format[16];
    int is_instrument;
};

int ag_native_scan(AgCatalogItem* out, int cap) {
    std::lock_guard<std::mutex> lock(gate());
    if (!catalog_ready()) {
        std::vector<Catalog> items;
        // lilv metadata only, no instances. VST3 and CLAP bundles must be loaded to be
        // listed, so they are scanned in worker processes (src/bundle_scan.rs,
        // ag_native_scan_bundle) where a crashing plugin cannot take the server down.
        collect_lv2(items, std::numeric_limits<int>::max());
        catalog_cache() = std::move(items);
        catalog_ready() = true;
    }
    // out == nullptr asks for the catalog size, so the caller can size its buffer.
    if (out == nullptr) {
        return static_cast<int>(catalog_cache().size());
    }
    const int count = std::min(cap, static_cast<int>(catalog_cache().size()));
    for (int index = 0; index < count; ++index) {
        std::memcpy(&out[index], &catalog_cache()[static_cast<size_t>(index)], sizeof(Catalog));
    }
    return count;
}

AgNative* ag_native_open(const char* id, float sample_rate, int max_block, int channels) {
    std::lock_guard<std::mutex> lock(gate());
    auto* instance = new Instance();
    if (id != nullptr && std::strncmp(id, "lv2:", 4) == 0) {
        instance->lv2 = open_lv2(id, sample_rate, max_block, channels);
        instance->kind = instance->lv2 != nullptr ? Kind::Lv2 : Kind::None;
    } else if (id != nullptr && std::strncmp(id, "vst3:", 5) == 0) {
        instance->vst3 = open_vst3(id, sample_rate, max_block, channels);
        instance->kind = instance->vst3 != nullptr ? Kind::Vst3 : Kind::None;
    } else if (id != nullptr && std::strncmp(id, "clap:", 5) == 0) {
        instance->clap = open_clap(id, sample_rate, max_block, channels);
        instance->kind = instance->clap != nullptr ? Kind::Clap : Kind::None;
    }
    if (instance->kind == Kind::None) {
        delete instance;
        return nullptr;
    }
    return reinterpret_cast<AgNative*>(instance);
}

void ag_native_close(AgNative* raw) {
    std::lock_guard<std::mutex> lock(gate());
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr) {
        return;
    }
    delete instance->lv2;
    delete instance->vst3;
    delete instance->clap;
    delete instance;
}

int ag_native_latency(AgNative* raw) {
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr) {
        return 0;
    }
    if (instance->kind == Kind::Lv2) {
        return instance->lv2->latency;
    }
    if (instance->kind == Kind::Vst3) {
        return instance->vst3->latency;
    }
    if (instance->kind == Kind::Clap) {
        return instance->clap->latency;
    }
    return 0;
}

int ag_native_param_count(AgNative* raw) {
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr) {
        return 0;
    }
    if (instance->kind == Kind::Lv2) {
        return static_cast<int>(instance->lv2->params.size());
    }
    if (instance->kind == Kind::Vst3) {
        return static_cast<int>(instance->vst3->params.size());
    }
    if (instance->kind == Kind::Clap) {
        return static_cast<int>(instance->clap->param_list.size());
    }
    return 0;
}

int ag_native_param(AgNative* raw, int index, char* name, int name_cap, float* minimum, float* maximum, float* current, int* automatable) {
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr || index < 0) {
        return 0;
    }
    if (instance->kind == Kind::Lv2) {
        if (index >= static_cast<int>(instance->lv2->params.size())) {
            return 0;
        }
        const Lv2Param& param = instance->lv2->params[static_cast<size_t>(index)];
        copy_cstr(name, static_cast<size_t>(name_cap), param.name.c_str());
        const float span = param.maximum - param.minimum;
        *minimum = param.minimum;
        *maximum = param.maximum;
        *current = span != 0.0f ? (param.current - param.minimum) / span : 0.0f;
        *automatable = param.automatable ? 1 : 0;
        return 1;
    }
    if (instance->kind == Kind::Vst3) {
        if (index >= static_cast<int>(instance->vst3->params.size())) {
            return 0;
        }
        const Vst3Param& param = instance->vst3->params[static_cast<size_t>(index)];
        copy_cstr(name, static_cast<size_t>(name_cap), param.name.c_str());
        *minimum = 0.0f;
        *maximum = 1.0f;
        *current = static_cast<float>(param.current);
        *automatable = param.automatable ? 1 : 0;
        return 1;
    }
    if (instance->kind == Kind::Clap) {
        if (index >= static_cast<int>(instance->clap->param_list.size())) {
            return 0;
        }
        const ClapParam& param = instance->clap->param_list[static_cast<size_t>(index)];
        copy_cstr(name, static_cast<size_t>(name_cap), param.name.c_str());
        const float span = param.maximum - param.minimum;
        *minimum = param.minimum;
        *maximum = param.maximum;
        *current = span != 0.0f ? (param.current - param.minimum) / span : 0.0f;
        *automatable = param.automatable ? 1 : 0;
        return 1;
    }
    return 0;
}

int ag_native_set_param(AgNative* raw, int index, float normalized) {
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr || index < 0) {
        return 0;
    }
    normalized = clampf(normalized, 0.0f, 1.0f);
    if (instance->kind == Kind::Lv2) {
        if (index >= static_cast<int>(instance->lv2->params.size())) {
            return 0;
        }
        Lv2Param& param = instance->lv2->params[static_cast<size_t>(index)];
        param.current = param.minimum + normalized * (param.maximum - param.minimum);
        if (param.port >= 0) {
            instance->lv2->controls[static_cast<size_t>(param.port)] = param.current;
        } else {
            param.touched = true;
        }
        return 1;
    }
    if (instance->kind == Kind::Vst3) {
        if (index >= static_cast<int>(instance->vst3->params.size()) || instance->vst3->controller == nullptr) {
            return 0;
        }
        Vst3Param& param = instance->vst3->params[static_cast<size_t>(index)];
        if (instance->vst3->controller2 != nullptr) {
            instance->vst3->controller2->beginEditFromHost(param.id);
        }
        const Steinberg::tresult status = instance->vst3->controller->setParamNormalized(param.id, normalized);
        if (instance->vst3->controller2 != nullptr) {
            instance->vst3->controller2->endEditFromHost(param.id);
        }
        if (status != Steinberg::kResultOk) {
            return 0;
        }
        param.current = instance->vst3->controller->getParamNormalized(param.id);
        instance->vst3->inbox.push(param.id, param.current);  // the processor hears it next block
        return 1;
    }
    if (instance->kind == Kind::Clap) {
        if (index >= static_cast<int>(instance->clap->param_list.size()) || instance->clap->params == nullptr) {
            return 0;
        }
        ClapParam& param = instance->clap->param_list[static_cast<size_t>(index)];
        param.current = param.minimum + normalized * (param.maximum - param.minimum);
        instance->clap->inbox.push(param.id, param.current);  // delivered as an event next block
        return 1;
    }
    return 0;
}

float ag_native_get_param(AgNative* raw, int index) {
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr || index < 0) {
        return 0.0f;
    }
    if (instance->kind == Kind::Lv2) {
        if (index >= static_cast<int>(instance->lv2->params.size())) {
            return 0.0f;
        }
        const Lv2Param& param = instance->lv2->params[static_cast<size_t>(index)];
        const float span = param.maximum - param.minimum;
        return span != 0.0f ? (param.current - param.minimum) / span : 0.0f;
    }
    if (instance->kind == Kind::Vst3) {
        if (index >= static_cast<int>(instance->vst3->params.size())) {
            return 0.0f;
        }
        Vst3Param& param = instance->vst3->params[static_cast<size_t>(index)];
        // Live: the plugin's editor and restored state change values behind our back.
        if (instance->vst3->controller != nullptr) {
            param.current = instance->vst3->controller->getParamNormalized(param.id);
        }
        return static_cast<float>(param.current);
    }
    if (instance->kind == Kind::Clap) {
        if (index >= static_cast<int>(instance->clap->param_list.size())) {
            return 0.0f;
        }
        ClapParam& param = instance->clap->param_list[static_cast<size_t>(index)];
        // Live: the plugin's own editor and a loaded state change values behind our back.
        double live = 0.0;
        if (instance->clap->params != nullptr && instance->clap->params->get_value(instance->clap->plugin, param.id, &live)) {
            param.current = static_cast<float>(live);
        }
        const float span = param.maximum - param.minimum;
        return span != 0.0f ? (param.current - param.minimum) / span : 0.0f;
    }
    return 0.0f;
}

void ag_native_process(AgNative* raw, float** audio, int channels, int frames) {
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr || audio == nullptr || channels <= 0 || frames <= 0) {
        return;
    }
    if (instance->kind == Kind::Lv2) {
        process_lv2(instance->lv2, audio, channels, frames);
    } else if (instance->kind == Kind::Vst3) {
        process_vst3(instance->vst3, audio, channels, frames);
    } else if (instance->kind == Kind::Clap) {
        process_clap(instance->clap, audio, channels, frames);
    }
}


// Three-byte MIDI messages for the next process() call (audio thread, like process).
void ag_native_midi(AgNative* raw, const uint8_t* events, int count) {
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr || events == nullptr) {
        return;
    }
    MidiQueue* queue = instance->kind == Kind::Lv2 ? &instance->lv2->midi
        : instance->kind == Kind::Vst3 ? &instance->vst3->midi
        : instance->kind == Kind::Clap ? &instance->clap->midi
        : nullptr;
    if (queue == nullptr) {
        return;
    }
    for (int index = 0; index < count && queue->count < MidiQueue::kCapacity; ++index) {
        std::memcpy(queue->data[queue->count++], events + index * 3, 3);
    }
}

// The DAW's play head for the next process() call (audio thread, like process).
void ag_native_set_transport(AgNative* raw, double bpm, int numerator, int denominator, int64_t samples, double ppq, int playing) {
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr) {
        return;
    }
    const Transport transport{true, bpm > 0.0 && std::isfinite(bpm) ? bpm : 120.0, numerator > 0 ? numerator : 4,
                              denominator > 0 ? denominator : 4, samples, std::isfinite(ppq) ? ppq : 0.0, playing != 0};
    if (instance->kind == Kind::Lv2) {
        instance->lv2->transport = transport;
        return;
    }
    if (instance->kind == Kind::Clap) {
        instance->clap->transport = transport;
        return;
    }
    if (instance->kind != Kind::Vst3 || instance->vst3 == nullptr) {
        return;
    }
    Steinberg::Vst::ProcessContext& context = instance->vst3->context;
    context.tempo = bpm > 0.0 ? bpm : 120.0;
    context.timeSigNumerator = numerator > 0 ? numerator : 4;
    context.timeSigDenominator = denominator > 0 ? denominator : 4;
    context.projectTimeSamples = samples;
    context.projectTimeMusic = ppq;
    context.state = Steinberg::Vst::ProcessContext::kTempoValid | Steinberg::Vst::ProcessContext::kTimeSigValid |
                    Steinberg::Vst::ProcessContext::kContTimeValid | Steinberg::Vst::ProcessContext::kProjectTimeMusicValid |
                    (playing != 0 ? Steinberg::Vst::ProcessContext::kPlaying : 0);
    instance->vst3->transport_from_host = true;
}

// Attach the plugin's own editor to nsview (main thread). Returns 1 with the editor size,
// 0 when the plugin has no editor (LV2 UIs are not hosted).
int ag_native_editor_open(AgNative* raw, void* nsview, int* width, int* height) {
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr || nsview == nullptr) {
        return 0;
    }
    if (instance->kind == Kind::Vst3 && instance->vst3 != nullptr && instance->vst3->controller != nullptr) {
        Vst3Plugin* self = instance->vst3;
        self->close_editor();
        Steinberg::IPlugView* view = self->controller->createView(Steinberg::Vst::ViewType::kEditor);
        if (view == nullptr) {
            return 0;
        }
        if (view->isPlatformTypeSupported(Steinberg::kPlatformTypeNSView) != Steinberg::kResultTrue) {
            view->release();
            return 0;
        }
        self->view = view;
        self->frame = new PlugFrame(nsview);
        view->setFrame(self->frame);
        Steinberg::ViewRect rect;
        if (view->getSize(&rect) == Steinberg::kResultOk && rect.getWidth() > 0 && rect.getHeight() > 0) {
            ag_ui_view_resized(nsview, rect.getWidth(), rect.getHeight());
        }
        if (view->attached(nsview, Steinberg::kPlatformTypeNSView) != Steinberg::kResultOk) {
            self->close_editor();
            return 0;
        }
        if (view->getSize(&rect) == Steinberg::kResultOk) {
            *width = rect.getWidth();
            *height = rect.getHeight();
        }
        return 1;
    }
    if (instance->kind == Kind::Clap && instance->clap != nullptr && instance->clap->gui != nullptr) {
        ClapPlugin* self = instance->clap;
        const clap_plugin_gui* gui = self->gui;
        self->close_editor();
        if (!gui->is_api_supported(self->plugin, CLAP_WINDOW_API_COCOA, false) ||
            !gui->create(self->plugin, CLAP_WINDOW_API_COCOA, false)) {
            return 0;
        }
        self->editor_parent = nsview;
        uint32_t w = 0, h = 0;
        if (gui->get_size(self->plugin, &w, &h) && w > 0 && h > 0) {
            ag_ui_view_resized(nsview, static_cast<int>(w), static_cast<int>(h));
        }
        clap_window window{};
        window.api = CLAP_WINDOW_API_COCOA;
        window.cocoa = nsview;
        if (!gui->set_parent(self->plugin, &window)) {
            gui->destroy(self->plugin);
            self->editor_parent = nullptr;
            return 0;
        }
        gui->show(self->plugin);
        if (gui->get_size(self->plugin, &w, &h)) {
            *width = static_cast<int>(w);
            *height = static_cast<int>(h);
        }
        return 1;
    }
    return 0;
}

void ag_native_editor_close(AgNative* raw) {
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr) {
        return;
    }
    if (instance->vst3 != nullptr) {
        instance->vst3->close_editor();
    }
    if (instance->clap != nullptr) {
        instance->clap->close_editor();
    }
}


// Scan one .vst3 or .clap bundle in this process (a scan worker). Returns the number of
// entries written; with out == nullptr, the number found.
int ag_native_scan_bundle(const char* path, AgCatalogItem* out, int cap) {
    if (path == nullptr) {
        return 0;
    }
    std::vector<Catalog> items;
    const std::filesystem::path bundle(path);
    if (bundle.extension() == ".vst3") {
        collect_vst3_bundle(bundle, items);
    } else if (bundle.extension() == ".clap") {
        collect_clap_bundle(bundle, items);
    }
    if (out == nullptr) {
        return static_cast<int>(items.size());
    }
    const int count = std::min(cap, static_cast<int>(items.size()));
    for (int index = 0; index < count; ++index) {
        std::memcpy(&out[index], &items[static_cast<size_t>(index)], sizeof(Catalog));
    }
    return count;
}


// The plugin's own state (what a DAW saves): VST3 component and controller state, CLAP state
// extension. Returns a malloc'd buffer (free with ag_native_free) or NULL when the plugin has
// none (LV2: its parameters are the state). Main thread.
static void append_u32(std::vector<uint8_t>& out, uint32_t v) {
    for (int i = 0; i < 4; ++i) out.push_back(static_cast<uint8_t>(v >> (8 * i)));
}
static bool read_u32(const uint8_t*& p, const uint8_t* end, uint32_t& v) {
    if (end - p < 4) return false;
    v = static_cast<uint32_t>(p[0]) | (static_cast<uint32_t>(p[1]) << 8) | (static_cast<uint32_t>(p[2]) << 16) | (static_cast<uint32_t>(p[3]) << 24);
    p += 4;
    return true;
}
static int64_t clap_write(const clap_ostream* stream, const void* buffer, uint64_t size) {
    auto* out = static_cast<std::vector<uint8_t>*>(stream->ctx);
    const auto* bytes = static_cast<const uint8_t*>(buffer);
    out->insert(out->end(), bytes, bytes + size);
    return static_cast<int64_t>(size);
}
struct ClapReader { const uint8_t* data; size_t len; size_t pos; };
static int64_t clap_read(const clap_istream* stream, void* buffer, uint64_t size) {
    auto* in = static_cast<ClapReader*>(stream->ctx);
    const size_t n = std::min<size_t>(static_cast<size_t>(size), in->len - in->pos);
    std::memcpy(buffer, in->data + in->pos, n);
    in->pos += n;
    return static_cast<int64_t>(n);
}

uint8_t* ag_native_get_state(AgNative* raw, size_t* out_len) {
    *out_len = 0;
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr) return nullptr;
    std::vector<uint8_t> out;
    if (instance->kind == Kind::Vst3 && instance->vst3 != nullptr && instance->vst3->component != nullptr) {
        // "AGS3" | component length | component state | controller length | controller state
        auto* component = new MemoryStream();
        if (instance->vst3->component->getState(component) != Steinberg::kResultOk) {
            component->release();
            return nullptr;
        }
        auto* controller = new MemoryStream();
        if (instance->vst3->controller == nullptr || instance->vst3->controller->getState(controller) != Steinberg::kResultOk) {
            controller->release();
            controller = new MemoryStream();
        }
        out = {'A', 'G', 'S', '3'};
        append_u32(out, static_cast<uint32_t>(component->bytes().size()));
        out.insert(out.end(), component->bytes().begin(), component->bytes().end());
        append_u32(out, static_cast<uint32_t>(controller->bytes().size()));
        out.insert(out.end(), controller->bytes().begin(), controller->bytes().end());
        component->release();
        controller->release();
    } else if (instance->kind == Kind::Clap && instance->clap != nullptr) {
        auto* state = static_cast<const clap_plugin_state*>(instance->clap->plugin->get_extension(instance->clap->plugin, CLAP_EXT_STATE));
        if (state == nullptr) return nullptr;
        clap_ostream stream{&out, clap_write};
        if (!state->save(instance->clap->plugin, &stream)) return nullptr;
    } else {
        return nullptr;
    }
    auto* buffer = static_cast<uint8_t*>(std::malloc(out.size() ? out.size() : 1));
    if (buffer == nullptr) return nullptr;
    std::memcpy(buffer, out.data(), out.size());
    *out_len = out.size();
    return buffer;
}

int ag_native_set_state(AgNative* raw, const uint8_t* data, size_t len) {
    auto* instance = reinterpret_cast<Instance*>(raw);
    if (instance == nullptr || data == nullptr || len == 0) return 0;
    if (instance->kind == Kind::Vst3 && instance->vst3 != nullptr && instance->vst3->component != nullptr) {
        if (len < 4 || std::memcmp(data, "AGS3", 4) != 0) return 0;
        const uint8_t* p = data + 4;
        const uint8_t* end = data + len;
        uint32_t component_len = 0, controller_len = 0;
        if (!read_u32(p, end, component_len) || static_cast<size_t>(end - p) < component_len) return 0;
        const uint8_t* component_data = p;
        p += component_len;
        if (!read_u32(p, end, controller_len) || static_cast<size_t>(end - p) < controller_len) return 0;
        const uint8_t* controller_data = p;
        Vst3Plugin* self = instance->vst3;
        auto* component = new MemoryStream(component_data, component_len);
        const bool ok = self->component->setState(component) == Steinberg::kResultOk;
        if (self->controller != nullptr) {
            component->rewind();
            self->controller->setComponentState(component);
            if (controller_len > 0) {
                auto* controller = new MemoryStream(controller_data, controller_len);
                self->controller->setState(controller);
                controller->release();
            }
            for (auto& param : self->params) {
                param.current = self->controller->getParamNormalized(param.id);
            }
        }
        component->release();
        return ok ? 1 : 0;
    }
    if (instance->kind == Kind::Clap && instance->clap != nullptr) {
        auto* state = static_cast<const clap_plugin_state*>(instance->clap->plugin->get_extension(instance->clap->plugin, CLAP_EXT_STATE));
        if (state == nullptr) return 0;
        ClapReader reader{data, len, 0};
        clap_istream stream{&reader, clap_read};
        return state->load(instance->clap->plugin, &stream) ? 1 : 0;
    }
    return 0;
}

void ag_native_free(void* p) { std::free(p); }

}  // extern "C"

