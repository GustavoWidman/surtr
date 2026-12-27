/* The only program of the benchmark's Linux. It says at which tick of the processor's clock
 * the kernel's own clock was at zero, and turns the machine off. */

#include <stdio.h>
#include <sys/io.h>
#include <sys/reboot.h>
#include <time.h>
#include <unistd.h>
#include <x86intrin.h>

static double seconds(void)
{
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return now.tv_sec + now.tv_nsec / 1e9;
}

int main(void)
{
    unsigned long long ticks = __rdtsc();
    double time = seconds();
    usleep(100000);
    double rate = (__rdtsc() - ticks) / (seconds() - time);

    char line[128];
    int length = snprintf(line, sizeof line, "kernel=%.0f\ninit=%llu\nrate=%.0f\n",
                          ticks - time * rate, ticks, rate);
    /* QEMU's debug port */
    iopl(3);
    for (int at = 0; at < length; at++)
        outb(line[at], 0xe9);
    reboot(RB_POWER_OFF);
}
