// Kick Lab for Akai MPC standalone: a thin shell between the MPC Plugin SDK and crates/kd-mpc.
// Rust owns the state; the plugin parameters are a mirror of it that the MPC's screen and Q-Links edit.
//
// SPDX-License-Identifier: MIT
#include "mpc_plugin.h"
#include "kd_mpc.h"

#include <atomic>
#include <cmath>
#include <string>
#include <vector>

class KickLab : public mpc::Plugin
{
public:
    static mpc::PluginInfo makeInfo()
    {
        mpc::PluginInfo i;
        i.name = "Kick Lab";
        i.vendor = "Kick Lab";
        i.uniqueId = MPC_FOURCC('K', 'k', 'L', 'b');  // == "uid" in plugin.json
        i.version = 1000;
        i.isInstrument = true;
        i.numInputs = 0;
        i.numOutputs = 2;
        return i;
    }

    KickLab() : mpc::Plugin(makeInfo()), kd_(kd_new(44100.0)), shared_(kd_ ? kd_shared(kd_) : nullptr)
    {
        if (kd_ == nullptr) std::abort();  // no thread or memory left: the plugin cannot exist
        const int n = kd_param_count(kd_);
        for (int i = 0; i < n; ++i)
        {
            const KdDef d = kd_param_def(kd_, i);
            mpc::Param p;
            p.id = d.id;
            p.name = d.name;
            p.name.reserve(24);  // method parameter names are rewritten in place
            p.min = d.min;
            p.max = d.max;
            p.def = d.def;
            p.logarithmic = d.logarithmic != 0;
            switch (d.kind)
            {
                case 1: p.kind = mpc::Param::Kind::Int; p.decimals = 0; break;
                case 2: p.kind = mpc::Param::Kind::Bool; break;
                case 3:
                {
                    p.kind = mpc::Param::Kind::Choice;
                    std::string c;
                    for (const char* s = d.choices;; ++s)
                    {
                        if (*s == '\n' || *s == '\0') { p.choices.push_back(c); c.clear(); }
                        else c += *s;
                        if (*s == '\0') break;
                    }
                    break;
                }
                default: p.kind = mpc::Param::Kind::Float; break;
            }
            // the pictures of the last hit and the formula: screen only, drawn from these
            const bool picture = p.id.rfind("wv", 0) == 0 || p.id.rfind("dw", 0) == 0
                                 || p.id.rfind("cv", 0) == 0 || p.id.rfind("fm", 0) == 0;
            // MPC does not redraw from a parameter that answers "can't be automated" (its pictures
            // stayed flat), so the drawn ones stay automatable; the formula is only value text
            if (p.id.rfind("fm", 0) == 0) p.automatable = false;
            picture_.push_back(picture);
            addParam(p);
            if (p.id == "method") method_ = i;
            if (p.id == "p1") firstSlot_ = i;
            if (p.id == "lane") lane_ = i;
            if (p.id == "moddie") die_[0] = i;
            if (p.id == "wheeldie") die_[1] = i;
            if (p.id == "popup") die_[2] = i;
            if (p.id == "rowmethod") die_[3] = i;
            if (p.id == "mathopen") die_[4] = i;
        }
        seen_.resize((size_t)n);
        drawn_.resize((size_t)n, 0.0f);
        for (int i = 0; i < n; ++i) seen_[(size_t)i] = get(i);
    }

    ~KickLab() override
    {
        kd_shared_free(shared_);
        kd_free(kd_);
    }

    void prepare(double sampleRate, int maxBlockSize) override
    {
        (void)maxBlockSize;
        kd_set_sample_rate(kd_, sampleRate);
    }

    void reset() override
    {
        kd_reset(kd_);
        if (loaded_.exchange(false, std::memory_order_acquire))
        {
            kd_take_changes(kd_);
            push(true);
        }
    }

    void process(mpc::ProcessContext& ctx) override
    {
        // controls the user moved since the last block
        for (int i = 0; i < numParams(); ++i)
        {
            const float v = get(i);
            if (v != seen_[(size_t)i])
            {
                seen_[(size_t)i] = v;
                kd_set(kd_, i, v);
            }
        }
        for (int e = 0; e < ctx.numMidiEvents; ++e)
        {
            const mpc::MidiEvent& m = ctx.midi[e];
            kd_midi(kd_, m.data[0], m.data[1], m.data[2], m.sampleOffset);
        }
        if (kd_take_changes(kd_)) push(false);
        const mpc::Transport& t = ctx.transport;
        const bool tempo = t.valid && t.tempoValid;
        kd_process(kd_, ctx.outputs[0], ctx.outputs[1], ctx.numFrames,
                   tempo && t.playing && t.ppqValid, tempo ? t.bpm : 0.0, t.ppqPos);
    }

    bool formatValue(int index, float plain, std::string& out) override
    {
        char text[32];
        if (kd_format(shared_, index, plain, lane_ >= 0 ? getInt(lane_) : 0, text, sizeof(text))) { out = text; return true; }
        if (firstSlot_ < 0 || index < firstSlot_ || index >= firstSlot_ + kSlots) return false;
        const int method = getInt(method_), slot = index - firstSlot_;
        const float v = kd_slot_value(shared_, method, slot, plain);
        if (std::isnan(v)) { out = "·"; return true; }
        const float a = std::fabs(v);
        std::snprintf(text, sizeof(text), a >= 1000 ? "%.0f" : a >= 100 ? "%.1f" : a >= 1 ? "%.2f" : "%.3f", (double)v);
        out = text;
        return true;
    }

    void saveExtraState(std::vector<uint8_t>& out) override
    {
        const size_t need = kd_save(shared_, nullptr, 0);
        const size_t at = out.size();
        out.resize(at + need + 4096);
        const size_t got = kd_save(shared_, out.data() + at, need + 4096);
        out.resize(at + (got <= need + 4096 ? got : 0));
    }

    void loadExtraState(const uint8_t* data, size_t size) override
    {
        if (kd_load(shared_, data, size)) loaded_.store(true, std::memory_order_release);
    }

private:
    static constexpr int kSlots = 25;

    // Write the Rust values into the parameters that differ (`all` after a project load).
    void push(bool all)
    {
        bool renamed = false;
        const int method = (int)std::lround(kd_get(kd_, method_));
        if (method != namedMethod_)
        {
            namedMethod_ = method;
            for (int s = 0; s < kSlots; ++s)
                const_cast<std::string&>(param(firstSlot_ + s).name).assign(kd_slot_name(kd_, method, s));
            renamed = true;
        }
        for (int i = 0; i < numParams(); ++i)
        {
            if (!all && get(i) != seen_[(size_t)i]) continue;  // the user is moving it: next block
            if (all && (i == die_[0] || i == die_[1] || i == die_[2] || i == die_[3] || i == die_[4])) continue;  // screen only, not project state
            const float w = kd_get(kd_, i);
            const mpc::Param& p = param(i);
            if (picture_[(size_t)i])
            {
                if (all) drawn_[(size_t)i] = w;
                // a loaded project may hold an old picture: leave it until the next hit draws over it
                if (w == drawn_[(size_t)i]) continue;
                drawn_[(size_t)i] = w;
            }
            if (std::fabs(w - get(i)) <= 1e-5f * (p.max - p.min))
            {
                seen_[(size_t)i] = get(i);  // loaded from the project: not a control the user moved
                continue;
            }
            set(i, w);
            seen_[(size_t)i] = get(i);
            notifyHostParameterChanged(i);
        }
        const uint64_t rows = kd_row_methods(shared_);
        if (rows != rowMethods_)
        {
            rowMethods_ = rows;
            renamed = true;
        }
        if (renamed) requestDisplayUpdate();
    }

    KdMpc* kd_;
    const KdShared* shared_;
    int method_ = 0;
    int firstSlot_ = -1;
    int lane_ = -1;
    int die_[5] = { -1, -1, -1, -1, -1 };
    int namedMethod_ = -1;
    uint64_t rowMethods_ = 0;
    std::atomic<bool> loaded_{false};
    std::vector<float> seen_;
    std::vector<bool> picture_;
    std::vector<float> drawn_;  // a picture's last value: written only when the drawing changes
};

MPC_PLUGIN_ENTRY(KickLab)
