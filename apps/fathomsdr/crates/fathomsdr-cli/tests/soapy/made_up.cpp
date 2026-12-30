// A made-up receiver for SoapySDR, to test without equipment. It could
// transmit, as a HackRF can, and writes down every call for the other
// direction in the file that FATHOMSDR_TEST_LOG names.

#include <SoapySDR/Device.hpp>
#include <SoapySDR/Errors.h>
#include <SoapySDR/Formats.hpp>
#include <SoapySDR/Registry.hpp>

#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstdlib>
#include <fstream>
#include <stdexcept>
#include <thread>

using SoapySDR::Kwargs;
using SoapySDR::Range;
using SoapySDR::RangeList;

// A carrier that is always on, in a little noise.
static const double CARRIER = 7110000.0;

static void note(const std::string &line)
{
    if (const char *path = std::getenv("FATHOMSDR_TEST_LOG"))
        std::ofstream(path, std::ios::app) << line << "\n";
}

static void receiving(int direction, const char *what)
{
    if (direction != SOAPY_SDR_RX)
        note(std::string("TRANSMIT ") + what);
}

class MadeUp : public SoapySDR::Device
{
    // small: 8 bits, as in a HackRF. whole: 12 bits in 16. float: as Airspy HF+.
    std::string kind;
    double rate = 1e6, center = 1e8, level = 14, phase = 0;
    bool automatic = false, voltage = false;
    uint64_t made = 0, reads = 0;
    uint32_t noise = 1;
    std::chrono::steady_clock::time_point began;

    double hiss()
    {
        noise = noise * 1664525u + 1013904223u;
        return (noise >> 8) / double(1 << 24) - 0.5;
    }

public:
    explicit MadeUp(const Kwargs &args) : kind(args.at("serial")) {}
    std::string getDriverKey() const override { return "madeup"; }
    std::string getHardwareKey() const override { return "Made up " + kind; }
    size_t getNumChannels(int) const override { return 1; }
    Kwargs getHardwareInfo() const override
    {
        return kind == "small" ? Kwargs{{"part id", "7"}, {"version", "2024.02.1"}} : Kwargs{{"index", "0"}};
    }

    // As HackRF names it. "whole" has the setting and not the voltage, as one
    // driver serves receivers with and without. "float" has neither.
    void writeSetting(const std::string &key, const std::string &value) override
    {
        note(key + " " + value);
        voltage = kind != "whole" && value == "true";
    }
    std::string readSetting(const std::string &key) const override
    {
        return key == "bias_tx" && kind != "float" ? (voltage ? "true" : "false") : "";
    }

    std::vector<std::string> listAntennas(int, size_t) const override { return {"A", "B"}; }
    void setAntenna(int d, size_t, const std::string &name) override
    {
        receiving(d, "antenna");
        note("antenna " + name);
    }

    bool hasGainMode(int, size_t) const override { return kind != "small"; }
    void setGainMode(int d, size_t, bool on) override
    {
        receiving(d, "gain mode");
        automatic = on;
    }
    std::vector<std::string> listGains(int, size_t) const override { return {"LNA"}; }
    void setGain(int d, size_t, double value) override
    {
        receiving(d, "gain");
        // In steps of 2 dB.
        level = 2 * std::round(value / 2);
    }
    double getGain(int, size_t) const override { return level; }
    Range getGainRange(int, size_t) const override { return Range(0, 40); }

    std::vector<std::string> listFrequencies(int, size_t) const override
    {
        return kind == "small" ? std::vector<std::string>{"RF"} : std::vector<std::string>{"RF", "CORR"};
    }
    void setFrequency(int d, size_t, double hz, const Kwargs &) override
    {
        receiving(d, "frequency");
        // Its range is said to end at 6 GHz, and it goes a little further.
        if (hz < 1e6 || hz > 6.1e9)
            throw std::runtime_error("cannot tune there");
        center = hz;
    }
    void setFrequency(int d, size_t, const std::string &name, double value, const Kwargs &) override
    {
        receiving(d, "frequency");
        note(name + " " + std::to_string(int(value)));
    }
    double getFrequency(int, size_t) const override { return center; }
    RangeList getFrequencyRange(int, size_t) const override { return {Range(1e6, 6e9)}; }

    void setSampleRate(int d, size_t, double value) override
    {
        receiving(d, "sample rate");
        rate = value;
    }
    double getSampleRate(int, size_t) const override { return rate; }
    RangeList getSampleRateRange(int, size_t) const override { return {Range(250e3, 250e3), Range(1e6, 20e6)}; }

    std::string getNativeStreamFormat(int, size_t, double &full) const override
    {
        full = kind == "small" ? 128 : kind == "whole" ? 2048 : 1;
        return kind == "small" ? SOAPY_SDR_CS8 : kind == "whole" ? SOAPY_SDR_CS16 : SOAPY_SDR_CF32;
    }
    SoapySDR::Stream *setupStream(int d, const std::string &format, const std::vector<size_t> &, const Kwargs &) override
    {
        receiving(d, "stream");
        double full;
        if (format != getNativeStreamFormat(d, 0, full))
            throw std::runtime_error("not the native format");
        return reinterpret_cast<SoapySDR::Stream *>(this);
    }
    void closeStream(SoapySDR::Stream *) override { note("closed"); }
    size_t getStreamMTU(SoapySDR::Stream *) const override { return 65536; }
    int activateStream(SoapySDR::Stream *, int, long long, size_t) override
    {
        began = std::chrono::steady_clock::now();
        return 0;
    }
    int deactivateStream(SoapySDR::Stream *, int, long long) override { return 0; }

    int readStream(SoapySDR::Stream *, void *const *buffs, size_t want, int &, long long &, long timeoutUs) override
    {
        // One loss after a second, and "gone" is unplugged then.
        if (made > rate && reads++ == 0)
        {
            if (kind == "gone")
                return SOAPY_SDR_STREAM_ERROR;
            if (kind == "whole")
                return SOAPY_SDR_OVERFLOW;
        }
        const size_t count = std::min<size_t>(want, 4096);
        const auto due = began + std::chrono::duration<double>((made + count) / rate);
        const auto now = std::chrono::steady_clock::now();
        if (due > now + std::chrono::microseconds(timeoutUs))
        {
            std::this_thread::sleep_for(std::chrono::microseconds(timeoutUs));
            return SOAPY_SDR_TIMEOUT;
        }
        std::this_thread::sleep_until(due);
        const double step = 2 * M_PI * (CARRIER - center) / rate;
        for (size_t n = 0; n < count; n++)
        {
            phase = std::fmod(phase + step, 2 * M_PI);
            const double iq[2] = {0.5 * std::cos(phase) + 0.05 * hiss(), 0.5 * std::sin(phase) + 0.05 * hiss()};
            for (size_t k = 0; k < 2; k++)
            {
                if (kind == "small")
                    static_cast<int8_t *>(buffs[0])[2 * n + k] = int8_t(std::lround(iq[k] * 128));
                else if (kind == "whole")
                    static_cast<int16_t *>(buffs[0])[2 * n + k] = int16_t(std::lround(iq[k] * 2048));
                else
                    static_cast<float *>(buffs[0])[2 * n + k] = float(iq[k]);
            }
        }
        made += count;
        return int(count);
    }
};

static std::vector<Kwargs> find(const Kwargs &args)
{
    std::vector<Kwargs> found;
    for (const char *serial : {"small", "whole", "float", "gone"})
    {
        if (args.count("serial") && args.at("serial") != serial)
            continue;
        found.push_back({{"serial", serial}, {"label", std::string("Made up ") + serial}});
    }
    return found;
}

static SoapySDR::Device *make(const Kwargs &args) { return new MadeUp(args); }

static SoapySDR::Registry registered("madeup", &find, &make, SOAPY_SDR_ABI_VERSION);
