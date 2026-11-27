#pragma once
#include <cstdint>
extern "C" {
void* ag_insert_create();
void ag_insert_destroy(void*);
bool ag_insert_prepare(void*, double, uint32_t, uint32_t);
void ag_insert_reset(void*);
uint32_t ag_insert_param_count();
bool ag_insert_param_info(uint32_t,char*,double*,double*,double*,int32_t*);
bool ag_insert_param_id(uint32_t,char*,uint32_t);
bool ag_insert_param_text(uint32_t,double,char*,uint32_t);
double ag_insert_get(void*,uint32_t);
double ag_insert_rate(void*);
float ag_insert_meter(void*,bool ppm,bool output,uint32_t channel);
bool ag_insert_set(void*,uint32_t,double);
bool ag_insert_toggle_ab(void*);
bool ag_insert_is_b(void*);
uint32_t ag_insert_latency(void*);
// Automation slots: names follow the loaded remote plug-ins, and values the server changes
// (its editor, a preset) are polled on the main thread.
bool ag_insert_param_name(void*,uint32_t,char*,uint32_t);
uint64_t ag_insert_names_revision(void*);
bool ag_insert_poll_param(void*,uint32_t* index,double* normalized);
bool ag_insert_process(void*,const float*const*,float*const*,uint32_t,uint32_t,bool);
bool ag_insert_process64(void*,const double*const*,double*const*,uint32_t,uint32_t,bool);
uint32_t ag_insert_save(void*,uint8_t*,uint32_t);
bool ag_insert_load(void*,const uint8_t*,uint32_t);

int32_t ag_insert_status(void*);
uint32_t ag_insert_num_available_plugins(void*);
bool ag_insert_get_available_plugin_ext(void*, uint32_t, char*, uint32_t, char*, uint32_t, char*, uint32_t, char*, uint32_t, char*, uint32_t);
bool ag_insert_load_plugin(void*, uint32_t);
uint32_t ag_insert_num_loaded_plugins(void*);
bool ag_insert_get_loaded_plugin(void*, uint32_t, char*, uint32_t, bool*, uint32_t*);
bool ag_insert_unload_plugin(void*, uint32_t);
bool ag_insert_set_plugin_bypassed(void*, uint32_t, bool);
bool ag_insert_set_plugin_oversampling(void*, uint32_t, uint32_t);
bool ag_insert_exchange_plugins(void*, uint32_t, uint32_t);
bool ag_insert_edit_plugin(void*, uint32_t);
bool ag_insert_hide_plugin(void*);
uint32_t ag_insert_num_presets(void*, uint32_t);
bool ag_insert_get_preset_name(void*, uint32_t, uint32_t, char*, uint32_t);
bool ag_insert_set_preset(void*, uint32_t, uint32_t);
uint32_t ag_insert_num_plugin_params(void*, uint32_t);
bool ag_insert_get_plugin_param_info(void*, uint32_t, uint32_t, char*, uint32_t, float*, float*);
bool ag_insert_set_plugin_param(void*, uint32_t, uint32_t, float);
bool ag_insert_connect(void*, const char*);
bool ag_insert_endpoint(void*, char*, uint32_t);
bool ag_insert_refresh_catalog(void*);
bool ag_insert_error(void*, char*, uint32_t);
bool ag_insert_connected(void*);
bool ag_insert_edit_plugin_at(void*, uint32_t, int32_t, int32_t);
bool ag_insert_next_screen(void*, void (*)(void*, const uint8_t*, uint32_t, int32_t, int32_t, int32_t, int32_t, int32_t, int32_t), void*);
bool ag_insert_editor_open(void*);
bool ag_insert_server_is_local(void*);
bool ag_insert_send_mouse(void*, uint8_t, float, float, bool, bool, bool, float, float);
bool ag_insert_send_key(void*, const uint16_t*, uint32_t);
}

extern "C" void ag_insert_midi(void*,uint32_t,uint8_t,uint8_t,uint8_t);
extern "C" void ag_insert_position(void*,double,int32_t,int32_t,int64_t,double,double,bool,bool,bool);

extern "C" bool ag_insert_retain(void*);
extern "C" bool ag_insert_alive(void*);
extern "C" void ag_insert_release(void*);
