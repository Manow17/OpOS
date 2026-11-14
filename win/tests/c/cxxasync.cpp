/* std::async: tasks run on other threads (MSVC's STL submits them to the
   Windows thread pool: CreateThreadpoolWork, SubmitThreadpoolWork and the
   rest; MinGW's libstdc++ starts a thread for each), values and exceptions
   come back through the future. The exceptions are thrown deep in the task
   (the destructors of its frames run first), cross to the caller of get(),
   and are caught there by type, by `...` and as a std::exception_ptr; also
   nested exceptions, deferred tasks, a future whose destructor waits for its
   task, shared futures, tasks that wait for each other and a hundred tasks
   at once. Only the order the language guarantees is printed. */
// toolchains: mt md md3 mingw-msvcrt mingw-ucrt
#include <stdio.h>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <exception>
#include <future>
#include <initializer_list>
#include <memory>
#include <mutex>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

static std::mutex trail_lock;
static std::string trail;

static void note(const char *what)
{
    std::lock_guard<std::mutex> g(trail_lock);
    trail += what;
    trail += ' ';
}

static std::string take_trail()
{
    std::lock_guard<std::mutex> g(trail_lock);
    std::string s;
    s.swap(trail);
    return s;
}

struct tracer {
    const char *name;
    explicit tracer(const char *n) : name(n) {}
    ~tracer() { note(name); }
};

struct app_error : std::runtime_error {
    int code;
    app_error(const char *what, int c) : std::runtime_error(what), code(c) {}
};

static int deep(int n)
{
    tracer t("frame");
    if (n == 0)
        throw app_error("deep failure", 7);
    return deep(n - 1) + 1;
}

static int level;

static void nest(int n)
{
    try {
        if (n == 0)
            throw std::logic_error("innermost");
        nest(n - 1);
    } catch (...) {
        level++;
        std::throw_with_nested(app_error("wrapped", n));
    }
}

int main(void)
{
    const std::thread::id main_id = std::this_thread::get_id();

    printf("values:\n");
    std::future<int> f = std::async(std::launch::async, [] { return 6 * 7; });
    printf("  valid before get: %d\n", (int)f.valid());
    printf("  value: %d\n", f.get());
    printf("  valid after get: %d\n", (int)f.valid());
    std::future<bool> other = std::async(std::launch::async, [main_id] { return std::this_thread::get_id() != main_id; });
    printf("  ran on another thread: %d\n", (int)other.get());
    auto add = [](int a, int b) { return a + b; };
    printf("  with arguments: %d\n", std::async(std::launch::async, add, 20, 22).get());
    int x = 5;
    std::async(std::launch::async, [](int &r) { r *= 2; }, std::ref(x)).get();
    printf("  by reference: %d\n", x);
    std::future<std::unique_ptr<int>> owned = std::async(std::launch::async, [] { return std::unique_ptr<int>(new int(99)); });
    printf("  a move-only value: %d\n", *owned.get());
    printf("  default policy: %d\n", std::async([] { return 5; }).get());
    std::future<int> empty;
    try {
        empty.get();
        printf("  wrong: an empty future gave a value\n");
    } catch (const std::future_error &e) {
        printf("  get() on a future without a state: no_state %d\n", (int)(e.code() == std::future_errc::no_state));
    }

    printf("exceptions across the future:\n");
    {
        std::future<int> t = std::async(std::launch::async, []() -> int { throw std::runtime_error("boom"); });
        t.wait();
        printf("  wait() did not throw, the future is valid: %d\n", (int)t.valid());
        try {
            t.get();
            printf("  wrong: no exception\n");
        } catch (const std::runtime_error &e) {
            printf("  runtime_error: %s\n", e.what());
        }
        printf("  valid after get: %d\n", (int)t.valid());
    }
    {
        std::future<int> t = std::async(std::launch::async, [] { return deep(3); });
        try {
            t.get();
            printf("  wrong: no exception\n");
        } catch (const app_error &e) {
            printf("  app_error %d \"%s\", frames unwound in the task: %s\n", e.code, e.what(), take_trail().c_str());
        }
    }
    {
        std::future<int> t = std::async(std::launch::async, []() -> int { throw 42; });
        try {
            t.get();
        } catch (int v) {
            printf("  an int: %d\n", v);
        }
        std::future<void> s = std::async(std::launch::async, []() -> void { throw std::string("a string"); });
        try {
            s.get();
        } catch (const std::string &v) {
            printf("  a string: %s\n", v.c_str());
        }
        std::future<void> u = std::async(std::launch::async, []() -> void { throw app_error("anything", 3); });
        try {
            u.get();
        } catch (...) {
            printf("  caught by ...\n");
            std::exception_ptr p = std::current_exception();
            try {
                std::rethrow_exception(p);
            } catch (const app_error &e) {
                printf("  rethrown from the exception_ptr: %d\n", e.code);
            }
        }
    }
    {
        std::future<void> t = std::async(std::launch::async, [] {
            try {
                throw std::logic_error("caught in the task");
            } catch (const std::logic_error &) {
                note("caught");
            }
            tracer t1("outer");
            try {
                tracer t2("inner");
                throw app_error("rethrown", 8);
            } catch (...) {
                note("rethrowing");
                throw;
            }
        });
        try {
            t.get();
        } catch (const app_error &e) {
            printf("  caught in the task, then rethrown across: %d \"%s\" (%s)\n", e.code, e.what(), take_trail().c_str());
        }
    }
    {
        std::future<void> t = std::async(std::launch::async, [] { nest(2); });
        try {
            t.get();
        } catch (const app_error &e) {
            int depth = 0;
            std::string chain = e.what();
            try {
                std::rethrow_if_nested(e);
            } catch (const app_error &inner) {
                depth++;
                chain += ", ";
                chain += inner.what();
                try {
                    std::rethrow_if_nested(inner);
                } catch (const app_error &innermost) {
                    depth++;
                    chain += ", ";
                    chain += innermost.what();
                    try {
                        std::rethrow_if_nested(innermost);
                    } catch (const std::logic_error &last) {
                        depth++;
                        chain += ", ";
                        chain += last.what();
                    }
                }
            }
            printf("  nested exceptions through the future: %d levels (%s), %d handlers ran\n", depth + 1, chain.c_str(), level);
        }
    }
    {
        std::shared_future<int> sf = std::async(std::launch::async, []() -> int { throw app_error("shared", 11); }).share();
        std::shared_future<int> sf2 = sf;
        int codes = 0;
        for (std::shared_future<int> *s : {&sf, &sf2, &sf}) {
            try {
                s->get();
            } catch (const app_error &e) {
                codes += e.code;
            }
        }
        printf("  a shared_future throws for every get(): %d\n", codes);
        std::shared_future<int> ok = std::async(std::launch::async, [] { return 17; }).share();
        std::shared_future<int> ok2 = ok;
        printf("  a shared_future gives its value to every copy: %d %d\n", ok.get(), ok2.get());
    }

    printf("deferred, waiting and discarding:\n");
    {
        std::future<int> d = std::async(std::launch::deferred, [main_id] { return std::this_thread::get_id() == main_id ? 1 : 0; });
        printf("  status of a deferred task: deferred %d\n", (int)(d.wait_for(std::chrono::seconds(0)) == std::future_status::deferred));
        printf("  it runs in get(), on the calling thread: %d\n", d.get());
        std::future<int> dt = std::async(std::launch::deferred, []() -> int { throw std::range_error("deferred throw"); });
        try {
            dt.get();
        } catch (const std::range_error &e) {
            printf("  a deferred task's exception: %s\n", e.what());
        }
        std::future<int> a = std::async(std::launch::async, [] { return 3; });
        printf("  wait_for on a task that finishes: ready %d\n", (int)(a.wait_for(std::chrono::seconds(60)) == std::future_status::ready));
    }
    {
        std::atomic<int> done(0);
        {
            std::future<void> t = std::async(std::launch::async, [&done] {
                std::this_thread::sleep_for(std::chrono::milliseconds(50));
                done = 1;
            });
        }
        printf("  a future's destructor waits for its task: %d\n", done.load());
    }
    {
        std::atomic<int> done(0);
        {
            std::future<void> t = std::async(std::launch::async, [&done] {
                done = 1;
                throw std::runtime_error("nobody asked");
            });
        }
        printf("  the exception of a future nobody used is dropped: %d\n", done.load());
    }

    printf("many tasks:\n");
    {
        const int n = 6;
        std::mutex m;
        std::condition_variable cv;
        int arrived = 0;
        std::vector<std::future<int>> tasks;
        for (int i = 0; i < n; i++) {
            tasks.push_back(std::async(std::launch::async, [&, i] {
                std::unique_lock<std::mutex> l(m);
                arrived++;
                cv.notify_all();
                bool all = cv.wait_for(l, std::chrono::seconds(60), [&] { return arrived == n; });
                return all ? i : -1;
            }));
        }
        int sum = 0;
        for (auto &t : tasks)
            sum += t.get();
        printf("  %d tasks that wait for each other, sum of their numbers: %d\n", n, sum);
    }
    {
        std::vector<std::future<int>> tasks;
        for (int i = 0; i < 100; i++) {
            tasks.push_back(std::async(std::launch::async, [i]() -> int {
                if (i % 5 == 0)
                    throw app_error("multiple of five", i);
                return i;
            }));
        }
        int sum = 0, returned = 0, thrown = 0, codes = 0;
        for (auto &t : tasks) {
            try {
                sum += t.get();
                returned++;
            } catch (const app_error &e) {
                thrown++;
                codes += e.code;
            }
        }
        printf("  100 tasks: %d returned (sum %d), %d threw (codes %d)\n", returned, sum, thrown, codes);
    }
    printf("done\n");
    return 0;
}
