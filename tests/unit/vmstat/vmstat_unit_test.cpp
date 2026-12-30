// SPDX-License-Identifier: MIT
// Copyright (c) 2026 caomengxuan666 <caomengxuan666@users.noreply.github.com>
#include "framework/winuxtest.h"

namespace {

int count_lines(const std::string& text) {
  int lines = 0;
  for (char c : text) {
    if (c == '\n') ++lines;
  }
  return lines;
}

}  // namespace

// Default report: procps vmstat.c header block and field row.
TEST(vmstat, vmstat_default_report) {
  Pipeline p;
  p.add(L"vmstat.exe", {});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("procs -----------memory----------") !=
              std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("swpd") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("buff") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("cache") != std::string::npos);
}

// `vmstat 1 2` prints the since-boot row plus one delta row.
TEST(vmstat, vmstat_delay_and_count) {
  Pipeline p;
  p.add(L"vmstat.exe", {L"1", L"2"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  // 2 header lines + 2 data rows.
  EXPECT_EQ(count_lines(r.stdout_text), 4);
}

// -y suppresses the since-boot row: `vmstat -y 1 2` prints 2 rows.
TEST(vmstat, vmstat_no_first) {
  Pipeline p;
  p.add(L"vmstat.exe", {L"-y", L"1", L"2"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_EQ(count_lines(r.stdout_text), 4);
}

// -s prints the event counter summary.
TEST(vmstat, vmstat_stats) {
  Pipeline p;
  p.add(L"vmstat.exe", {L"-s"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("total memory") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("total swap") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("CPU context switches") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("forks") != std::string::npos);
}

// -f prints only the fork count and exits (procps vmstat.c handles it
// during option parsing).
TEST(vmstat, vmstat_forks_only) {
  Pipeline p;
  p.add(L"vmstat.exe", {L"-f"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stdout_text.find("forks") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("procs ---") == std::string::npos);
}

TEST(vmstat, forks_stops_the_product_parser_in_option_order) {
  // A later help request, a bad option or an ambiguous abbreviation
  // must not preempt the fork count, even within one option group.
  for (const auto &args :
       std::vector<std::vector<std::wstring>>{{L"vmstat", L"-f", L"--help"},
                                              {L"vmstat", L"--forks", L"-V"},
                                              {L"vmstat", L"-nwfX"},
                                              {L"vmstat", L"--for", L"--d"}}) {
    Pipeline p;
    p.add(L"winuxcmd.exe", args);
    const auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stderr_text.empty());
    EXPECT_EQ(count_lines(r.stdout_text), 1);
    EXPECT_TRUE(r.stdout_text.ends_with(" forks\n"));
  }
}

TEST(vmstat, forks_does_not_override_a_value_or_an_earlier_error) {
  Pipeline bad_unit;
  bad_unit.add(L"vmstat.exe", {L"-S", L"z", L"-f"});
  const auto bad = bad_unit.run();
  EXPECT_EQ(bad.exit_code, 1);
  EXPECT_TRUE(bad.stdout_text.empty());
  EXPECT_FALSE(bad.stderr_text.empty());

  Pipeline version;
  version.add(L"vmstat.exe", {L"--version"});
  const auto baseline = version.run();
  EXPECT_EQ(baseline.exit_code, 0);
  EXPECT_FALSE(baseline.stdout_text.empty());
  for (const auto &args :
       std::vector<std::vector<std::wstring>>{{L"--version", L"-f"},
                                              {L"-p", L"-f", L"--version"},
                                              {L"-pf", L"--version"}}) {
    Pipeline p;
    p.add(L"vmstat.exe", args);
    const auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stderr_text.empty());
    EXPECT_EQ(r.stdout_text, baseline.stdout_text);
  }
}

// -d / -D print disk statistics.
TEST(vmstat, vmstat_disk_modes) {
  {
    Pipeline p;
    p.add(L"vmstat.exe", {L"-d"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.find("disk- ") != std::string::npos);
  }
  {
    Pipeline p;
    p.add(L"vmstat.exe", {L"-D"});
    auto r = p.run();
    EXPECT_EQ(r.exit_code, 0);
    EXPECT_TRUE(r.stdout_text.find("disks") != std::string::npos);
    EXPECT_TRUE(r.stdout_text.find("total reads") != std::string::npos);
  }
}

// -m on Windows has no /proc/slabinfo to read; the port maps the slab
// table onto the kernel pool-tag allocator statistics instead (the
// Windows face recorded in vmstat.rs), so -m prints the pool-tag table
// under the slab header (Cache Num Total Size Pages) and exits 0. The
// procps-ng 4.0.4 failure shape ("Unable to create slabinfo
// structure", exit 1) applies to a Linux kernel without slabinfo,
// not to this port.
TEST(vmstat, vmstat_slabs_unavailable) {
  Pipeline p;
  p.add(L"vmstat.exe", {L"-m"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 0);
  EXPECT_TRUE(r.stderr_text.empty());
  EXPECT_TRUE(r.stdout_text.find("Cache") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Num") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Total") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Size") != std::string::npos);
  EXPECT_TRUE(r.stdout_text.find("Pages") != std::string::npos);
}

// An unknown -S unit is an error (procps vmstat.c message shape).
TEST(vmstat, vmstat_bad_unit) {
  Pipeline p;
  p.add(L"vmstat.exe", {L"-S", L"z"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("-S requires k, K, m or M") !=
              std::string::npos);
}

// A zero delay is rejected.
TEST(vmstat, vmstat_zero_delay) {
  Pipeline p;
  p.add(L"vmstat.exe", {L"0"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("delay must be positive integer") !=
              std::string::npos);
}

// An unknown partition is reported and exits 1.
TEST(vmstat, vmstat_partition_not_found) {
  Pipeline p;
  p.add(L"vmstat.exe", {L"-p", L"NoSuchVolume12345"});

  auto r = p.run();

  EXPECT_EQ(r.exit_code, 1);
  EXPECT_TRUE(r.stderr_text.find("not found") != std::string::npos);
}
