// C ABI of crates/kd-mpc (the lab's state and note logic in Rust).
#pragma once
#include <cstddef>
#include <cstdint>

extern "C" {
struct KdMpc;
struct KdShared;
struct KdDef {
    const char* id;
    const char* name;
    int32_t kind;         // 0 float, 1 int, 2 bool, 3 choice
    int32_t logarithmic;
    float min, max, def;
    const char* choices;  // '\n' separated
};
KdMpc* kd_new(double sampleRate);
void kd_free(KdMpc*);
int32_t kd_param_count(const KdMpc*);
KdDef kd_param_def(const KdMpc*, int32_t);
float kd_get(const KdMpc*, int32_t);
void kd_set(KdMpc*, int32_t, float);
uint64_t kd_row_methods(const KdShared*);
const char* kd_slot_name(const KdMpc*, int32_t method, int32_t slot);
int32_t kd_format(const KdShared*, int32_t index, float plain, int32_t lane, char* out, size_t cap);
float kd_slot_value(const KdShared*, int32_t method, int32_t slot, float unit);
void kd_set_sample_rate(KdMpc*, double);
void kd_reset(KdMpc*);
void kd_midi(KdMpc*, uint8_t status, uint8_t d1, uint8_t d2, int32_t offset);
int32_t kd_take_changes(KdMpc*);
void kd_process(KdMpc*, float* left, float* right, int32_t frames, int32_t playing, double tempo, double beat);
const KdShared* kd_shared(const KdMpc*);
void kd_shared_free(const KdShared*);
size_t kd_save(const KdShared*, uint8_t* out, size_t cap);
int32_t kd_load(const KdShared*, const uint8_t* data, size_t len);
}
