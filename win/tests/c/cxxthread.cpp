/* C++ threads and exceptions: `std::thread` (MSVC: `_beginthreadex`; MinGW:
   winpthreads), `std::mutex`, `std::promise` and `std::future` carrying an
   exception from one thread to another, and exceptions thrown and caught in
   several threads at once. */
// toolchains: mt md md3 mingw-msvcrt mingw-ucrt
#include <stdio.h>
#include <exception>
#include <future>
#include <mutex>
#include <stdexcept>
#include <thread>
#include <vector>

static std::mutex lock;
static int total;

static void worker(int id)
{
    int mine = 0;
    for (int i = 0; i < 300; i++) {
        try {
            if (i % 2)
                throw id * 1000 + i;
            throw std::runtime_error("even");
        } catch (int v) {
            mine += v % 7;
        } catch (std::exception &) {
            mine += 1;
        }
    }
    std::lock_guard<std::mutex> g(lock);
    total += mine;
}

int main(void)
{
    printf("threads and exceptions:\n");
    std::vector<std::thread> threads;
    for (int i = 0; i < 4; i++)
        threads.emplace_back(worker, i);
    for (auto &t : threads)
        t.join();
    printf("  four threads, total %d\n", total);

    std::promise<int> p;
    std::future<int> f = p.get_future();
    std::thread setter([&p] {
        try {
            throw std::logic_error("set in a thread");
        } catch (...) {
            p.set_exception(std::current_exception());
        }
    });
    try {
        f.get();
        printf("  wrong: no exception\n");
    } catch (std::logic_error &e) {
        printf("  the future's exception: %s\n", e.what());
    }
    setter.join();

    /* A packaged task run on a thread: the exception it throws is in the
       future. (cxxasync.cpp does the same through `std::async`.) */
    std::packaged_task<int()> task([]() -> int { throw std::runtime_error("from the task"); });
    std::future<int> result = task.get_future();
    std::thread runner(std::move(task));
    try {
        result.get();
    } catch (std::runtime_error &e) {
        printf("  packaged_task: %s\n", e.what());
    }
    runner.join();
    printf("done\n");
    /* The machine's processors (MSVC's library counts them with
       GetLogicalProcessorInformationEx). */
    printf("hardware_concurrency() > 0: %s\n", std::thread::hardware_concurrency() > 0 ? "yes" : "no");
    return 0;
}
