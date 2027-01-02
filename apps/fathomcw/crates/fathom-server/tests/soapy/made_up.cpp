// A made-up receiver for SoapySDR, to test without equipment. It hears one
// station sending Morse. It could transmit, as some boards can, and writes
// down every call for the other direction in the file that FATHOM_TEST_LOG
// names.

#include <SoapySDR/Device.hpp>
#include <SoapySDR/Errors.h>
#include <SoapySDR/Formats.hpp>
#include <SoapySDR/Registry.hpp>

#include <chrono>
#include <cmath>
#include <complex>
#include <cstdlib>
#include <fstream>
#include <map>
#include <stdexcept>
#include <thread>

using SoapySDR::Kwargs;
using SoapySDR::Range;
using SoapySDR::RangeList;

static void note(const std::string &line)
{
    if (const char *path = std::getenv("FATHOM_TEST_LOG"))
        std::ofstream(path, std::ios::app) << line << "\n";
}

static void receiving(int direction, const char *what)
{
    if (direction != SOAPY_SDR_RX)
        note(std::string("TRANSMIT ") + what);
}

// Whether the key is down in each dot's time.
static std::vector<bool> keyed(const std::string &text)
{
    static const std::map<char, std::string> CODE = {
        {'A', ".-"}, {'B', "-..."}, {'C', "-.-."}, {'D', "-.."}, {'E', "."}, {'K', "-.-"},
        {'M', "--"}, {'Q', "--.-"}, {'W', ".--"}, {'X', "-..-"}, {'Y', "-.--"}, {'1', ".----"}};
    std::vector<bool> key;
    for (const char letter : text)
    {
        if (letter == ' ')
        {
            key.insert(key.end(), 4, false);
            continue;
        }
        for (const char mark : CODE.at(letter))
        {
            key.insert(key.end(), mark == '-' ? 3 : 1, true);
            key.push_back(false);
        }
        key.insert(key.end(), 2, false);
    }
    key.insert(key.end(), 20, false);
    return key;
}

class MadeUp : public SoapySDR::Device
{
    const std::string serial;
    const double carrier;
    const std::vector<bool> key;
    double rate = 1e6, center = 1e8, phase = 0;
    uint64_t made = 0;
    bool lost = false;
    uint32_t noise = 1;
    std::chrono::steady_clock::time_point began;

    float hiss()
    {
        noise = noise * 1664525u + 1013904223u;
        return float((noise >> 8) / double(1 << 24) - 0.5);
    }

public:
    explicit MadeUp(const Kwargs &args)
        : serial(args.at("serial")), carrier(serial == "one" ? 7032000.0 : 14026500.0),
          key(keyed(serial == "one" ? "CQ CQ DE K1ABC K1ABC" : "CQ CQ DE W1AMXY W1AMXY"))
    {
    }
    std::string getDriverKey() const override { return "madeup"; }
    std::string getHardwareKey() const override { return "Made up " + serial; }
    size_t getNumChannels(int) const override { return 1; }

    std::vector<std::string> listAntennas(int, size_t) const override { return {"A", "B"}; }
    void setAntenna(int d, size_t, const std::string &name) override
    {
        receiving(d, "antenna");
        note(serial + " antenna " + name);
    }

    bool hasGainMode(int, size_t) const override { return true; }
    void setGainMode(int d, size_t, bool on) override
    {
        receiving(d, "gain mode");
        note(serial + (on ? " automatic" : " by hand"));
    }
    void setGain(int d, size_t, double value) override
    {
        receiving(d, "gain");
        note(serial + " gain " + std::to_string(int(value)));
    }
    Range getGainRange(int, size_t) const override { return Range(0, 40); }

    std::vector<std::string> listFrequencies(int, size_t) const override { return {"RF"}; }
    void setFrequency(int d, size_t, double hz, const Kwargs &) override
    {
        receiving(d, "frequency");
        note(serial + " at " + std::to_string(int(hz)));
        center = hz;
    }
    double getFrequency(int, size_t) const override { return center; }

    void setSampleRate(int d, size_t, double value) override
    {
        receiving(d, "sample rate");
        note(serial + " rate " + std::to_string(int(value)));
        rate = value;
    }
    double getSampleRate(int, size_t) const override { return rate; }
    RangeList getSampleRateRange(int, size_t) const override { return {Range(250e3, 250e3), Range(1e6, 20e6)}; }

    SoapySDR::Stream *setupStream(int d, const std::string &format, const std::vector<size_t> &, const Kwargs &) override
    {
        receiving(d, "stream");
        if (format != SOAPY_SDR_CF32)
            throw std::runtime_error("no such format");
        return reinterpret_cast<SoapySDR::Stream *>(this);
    }
    void closeStream(SoapySDR::Stream *) override { note(serial + " closed"); }
    size_t getStreamMTU(SoapySDR::Stream *) const override { return 65536; }
    int activateStream(SoapySDR::Stream *, int, long long, size_t) override
    {
        began = std::chrono::steady_clock::now();
        return 0;
    }
    int deactivateStream(SoapySDR::Stream *, int, long long) override { return 0; }

    int readStream(SoapySDR::Stream *, void *const *buffs, size_t want, int &, long long &, long timeoutUs) override
    {
        // One loss after two seconds.
        if (made > 2 * rate && !lost)
        {
            lost = true;
            return SOAPY_SDR_OVERFLOW;
        }
        const size_t count = std::min<size_t>(want, 4096);
        const auto due = began + std::chrono::duration<double>((made + count) / rate);
        if (due > std::chrono::steady_clock::now() + std::chrono::microseconds(timeoutUs))
        {
            std::this_thread::sleep_for(std::chrono::microseconds(timeoutUs));
            return SOAPY_SDR_TIMEOUT;
        }
        std::this_thread::sleep_until(due);
        // A signal of its own at the centre, as many receivers have.
        const std::complex<float> own(0.3f, 0.1f);
        const double step = 2 * M_PI * (carrier - center) / rate;
        auto *out = static_cast<std::complex<float> *>(buffs[0]);
        for (size_t n = 0; n < count; n++)
        {
            phase = std::fmod(phase + step, 2 * M_PI);
            // 24 words a minute.
            const size_t dot = size_t((made + n) / (0.05 * rate));
            const float level = key[dot % key.size()] ? 0.1f : 0.0f;
            out[n] = own + std::complex<float>(level * float(std::cos(phase)) + 0.1f * hiss(),
                                               level * float(std::sin(phase)) + 0.1f * hiss());
        }
        made += count;
        return int(count);
    }
};

static std::vector<Kwargs> find(const Kwargs &args)
{
    std::vector<Kwargs> found;
    for (const char *serial : {"one", "two"})
    {
        if (args.count("serial") && args.at("serial") != serial)
            continue;
        found.push_back({{"serial", serial}, {"label", std::string("Made up ") + serial}});
    }
    return found;
}

static SoapySDR::Device *make(const Kwargs &args) { return new MadeUp(args); }

static SoapySDR::Registry registered("madeup", &find, &make, SOAPY_SDR_ABI_VERSION);
