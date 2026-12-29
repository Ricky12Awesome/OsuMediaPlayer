#include <realm/db.hpp>
#include <realm/history.hpp>
#include <realm/list.hpp>
#include <realm/query.hpp>
#include <realm/table_view.hpp>
#include <realm/transaction.hpp>

#ifdef _WIN32
#ifndef NOMINMAX
#define NOMINMAX
#endif
#include <windows.h>
#endif

#include <algorithm>
#include <cmath>
#include <cstring>
#include <limits>
#include <stdexcept>
#include <unordered_set>
#include <vector>

namespace
{
using namespace realm;
using Emit = int (*)(void *, int, const char *, size_t);

// Kinds of records, in the order reader.rs lists them. A pulse has no data. It reports progress
// and lets Rust cancel while there is nothing else to send.
enum class Kind : int { collections, set, map, pulse, error };

// Each callback receives one record encoded in bincode 1's fixed-width, little-endian layout.
struct Record {
    std::vector<char> bytes;

    void integer(uint64_t value)
    {
        char encoded[sizeof(value)];
        for (size_t i = 0; i < sizeof(encoded); ++i)
            encoded[i] = static_cast<char>(value >> (i * 8));
        bytes.insert(bytes.end(), encoded, encoded + sizeof(encoded));
    }

    void number(Mixed value, double scale = 1)
    {
        double number = value.is_type(type_Double)  ? value.get_double()
                        : value.is_type(type_Float) ? value.get_float()
                        : value.is_type(type_Int)   ? static_cast<double>(value.get_int())
                                                    : 0;
        number = std::isfinite(number) ? std::max(0.0, number * scale) : 0;
        uint64_t bits;
        static_assert(sizeof(bits) == sizeof(number));
        std::memcpy(&bits, &number, sizeof(bits));
        integer(bits);
    }

    void string(StringData string)
    {
        integer(string.size());
        if (!string.is_null() && string.size())
            bytes.insert(bytes.end(), string.data(), string.data() + string.size());
    }

    void string(Mixed value) { string(value.is_type(type_String) ? value.get_string() : StringData{}); }

    void strings(const Obj &object, ColKey column)
    {
        if (!column) {
            integer(0);
            return;
        }
        auto list = object.get_list<StringData>(column);
        integer(list.size());
        for (size_t i = 0; i < list.size(); ++i)
            string(list.get(i));
    }

    void date(Mixed value)
    {
        auto date = value.is_type(type_Timestamp) ? value.get_timestamp() : Timestamp{};
        auto seconds = date.get_seconds();
        constexpr auto max_seconds = std::numeric_limits<int64_t>::max() / 1000 - 1;
        integer(seconds >= 0 && seconds <= max_seconds
                    ? std::max<int64_t>(0, seconds * 1000 + date.get_nanoseconds() / 1000000)
                    : 0);
    }
};

Mixed get(const Obj &object, ColKey column)
{
    return column ? object.get_any(column) : Mixed{};
}

void read(const char *path, Emit emit, void *context)
{
    DBOptions options;
    options.no_create = true;
    options.allow_file_format_upgrade = false;
    // Core also copies a database before upgrading it, and deletes such copies once they are old.
    options.backup_at_file_format_change = false;
    options.to_be_deleted.clear();
    auto db = DB::create(make_in_realm_history(), path, options);
    auto snapshot = db->start_read();
    Record record;
    auto send = [&](Kind kind) {
        auto ok = emit(context, static_cast<int>(kind), record.bytes.data(), record.bytes.size()) != 0;
        record.bytes.clear();
        return ok;
    };
    if (auto collections = snapshot->get_table("class_BeatmapCollection")) {
        auto name = collections->get_column_key("Name");
        auto hashes = collections->get_column_key("BeatmapMD5Hashes");
        record.integer(collections->size());
        for (const auto &collection : *collections) {
            record.string(get(collection, name));
            record.strings(collection, hashes);
        }
        if (!send(Kind::collections))
            return;
    }

    auto maps = snapshot->get_table("class_Beatmap");
    if (!maps)
        throw std::runtime_error("Realm has no Beatmap table");
    auto set_column = maps->get_column_key("BeatmapSet");
    auto metadata_column = maps->get_column_key("Metadata");
    if (!set_column || !metadata_column)
        throw std::runtime_error("Realm Beatmap schema is missing links");
    auto metadata_table = maps->get_link_target(metadata_column);
    auto sets = maps->get_link_target(set_column);
    auto files_column = sets->get_column_key("Files");
    auto usage_table = files_column ? sets->get_link_target(files_column) : ConstTableRef{};
    auto filename = usage_table ? usage_table->get_column_key("Filename") : ColKey{};
    auto file = usage_table ? usage_table->get_column_key("File") : ColKey{};
    auto hash = file ? usage_table->get_link_target(file)->get_column_key("Hash") : ColKey{};
    const ColKey set_dates[] = {sets->get_column_key("DateAdded"), sets->get_column_key("DateSubmitted"),
                                sets->get_column_key("DateRanked")};
    auto deleted_column = sets->get_column_key("DeletePending");
    auto online_column = sets->get_column_key("OnlineID");

    const ColKey map_hashes[] = {maps->get_column_key("Hash"), maps->get_column_key("MD5Hash"),
                                 maps->get_column_key("OnlineMD5Hash")};
    auto name = maps->get_column_key("DifficultyName");
    auto length = maps->get_column_key("Length");
    auto bpm = maps->get_column_key("BPM");
    auto stars = maps->get_column_key("StarRating");
    auto status_column = maps->get_column_key("Status");
    auto local = maps->get_column_key("LastLocalUpdate");
    auto online_update = maps->get_column_key("LastOnlineUpdate");
    auto played = maps->get_column_key("LastPlayed");

    auto title = metadata_table->get_column_key("Title");
    auto unicode = metadata_table->get_column_key("TitleUnicode");
    const ColKey metadata_strings[] = {
        title, unicode, metadata_table->get_column_key("Artist"), metadata_table->get_column_key("ArtistUnicode"),
        metadata_table->get_column_key("Source"), metadata_table->get_column_key("Tags"),
        metadata_table->get_column_key("AudioFile"), metadata_table->get_column_key("BackgroundFile"),
    };
    auto user_tags = metadata_table->get_column_key("UserTags");
    auto ordered = maps->where().find_all();
    if (title && unicode)
        ordered.sort(SortDescriptor({{metadata_column, unicode}, {metadata_column, title}}, {true, true}));

    std::unordered_set<int64_t> seen_sets;
    for (size_t i = 0; i < ordered.size(); ++i) {
        if (i % 64 == 0 && !send(Kind::pulse))
            return;
        auto map = ordered.get_object(i);
        if (map.is_null(set_column) || map.is_null(metadata_column))
            continue;
        auto set = map.get_linked_object(set_column);
        auto deleted = get(set, deleted_column);
        if (deleted.is_type(type_Bool) && deleted.get_bool())
            continue;
        auto online = get(set, online_column);
        if (!online.is_type(type_Int))
            continue;
        auto key = set.get_key().value;
        if (seen_sets.find(key) == seen_sets.end()) {
            auto references = set.get_backlink_count(*maps, set_column);
            if (references > 1)
                seen_sets.insert(key);
            record.integer(key);
            record.integer(online.get_int());
            for (auto column : set_dates)
                record.date(get(set, column));
            record.integer(references);
            if (files_column) {
                auto files = set.get_linklist(files_column);
                record.integer(files.size());
                for (size_t j = 0; j < files.size(); ++j) {
                    auto usage = files.get_object(j);
                    record.string(get(usage, filename));
                    record.string(file && !usage.is_null(file) ? get(usage.get_linked_object(file), hash)
                                                               : Mixed{});
                }
            } else {
                record.integer(0);
            }
            if (!send(Kind::set))
                return;
        }

        auto metadata = map.get_linked_object(metadata_column);
        record.integer(key);
        for (auto column : map_hashes)
            record.string(get(map, column));
        record.string(get(map, name));
        for (auto column : metadata_strings)
            record.string(get(metadata, column));
        record.strings(metadata, user_tags);
        record.number(get(map, length), 0.001);
        record.number(get(map, bpm));
        record.number(get(map, stars));
        auto status = get(map, status_column);
        record.integer(status.is_type(type_Int) ? status.get_int() : 0);
        auto local_update = get(map, local);
        record.date(local_update.is_null() ? get(map, online_update) : local_update);
        record.date(get(map, played));
        if (!send(Kind::map))
            return;
    }
}
} // namespace

// Rust learns the outcome from the callback alone, so every failure has to be sent.
extern "C" void osu_realm_read(const char *path, Emit emit, void *context) noexcept
{
    constexpr auto error_kind = static_cast<int>(Kind::error);
    try {
        read(path, emit, context);
    } catch (const std::exception &error) {
        emit(context, error_kind, error.what(), std::strlen(error.what()));
    } catch (...) {
        constexpr char message[] = "Unknown Realm Core error";
        emit(context, error_kind, message, sizeof(message) - 1);
    }
}

#ifdef _WIN32
extern "C" uint32_t osu_realm_file_stamp(void *handle, uint64_t *stamp) noexcept
{
    BY_HANDLE_FILE_INFORMATION identity{};
    FILE_BASIC_INFO times{};
    if (!GetFileInformationByHandle(handle, &identity) ||
        !GetFileInformationByHandleEx(handle, FileBasicInfo, &times, sizeof(times)))
        return GetLastError();

    stamp[0] = identity.dwVolumeSerialNumber;
    stamp[1] = (uint64_t(identity.nFileIndexHigh) << 32) | identity.nFileIndexLow;
    stamp[2] = (uint64_t(identity.nFileSizeHigh) << 32) | identity.nFileSizeLow;
    stamp[3] = times.LastWriteTime.QuadPart;
    stamp[4] = times.ChangeTime.QuadPart;
    stamp[5] = times.CreationTime.QuadPart;
    stamp[6] = 0;
    return 0;
}
#endif
