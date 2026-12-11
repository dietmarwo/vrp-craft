#include <chrono>
#include <climits>
#include <iostream>
#include <stdexcept>
#include <string>

#include "Genetic.h"
#include "LocalSearch.h"
#include "Split.h"

int main(int argc, char **argv)
{
    using Clock = std::chrono::steady_clock;
    auto micros = [](Clock::duration duration) {
        return std::chrono::duration_cast<std::chrono::microseconds>(duration).count();
    };
    try {
        if (argc != 6)
            throw std::invalid_argument("usage: hgs-benchmark INSTANCE SOLUTION SEED iterations|time BUDGET");
        const std::string mode(argv[4]);
        const int budget = std::stoi(argv[5]);
        if ((mode != "iterations" && mode != "time") || budget < 0)
            throw std::invalid_argument("invalid budget");
        auto setupStart = Clock::now();
        Params params(argv[1], INT_MAX, std::stoi(argv[3]));
        Split split(&params);
        LocalSearch localSearch(&params);
        const auto start = Clock::now();
        const auto deadline = mode == "time"
            ? setupStart + std::chrono::milliseconds(budget) : Clock::time_point::max();
        if (start >= deadline) {
            std::cout << "status\tno_feasible_found\tsetup_deadline\n";
            return 3;
        }
        Population population(&params, &split, &localSearch, deadline);
        Genetic solver(&params, &split, &population, &localSearch);
        const int maxIter = mode == "iterations" ? budget : INT_MAX;
        const int patience = mode == "iterations" ? INT_MAX : 20000;
        const int iterations = solver.benchmarkRun(patience, maxIter, deadline);
        const auto end = Clock::now();
        if (population.getBestFound() == nullptr) {
            std::cout << "status\tno_feasible_found\tsearch_deadline\n";
            return 3;
        }
        population.getBestFound()->exportCVRPLibFormat(argv[2]);
        std::cout << "benchmark\t" << iterations << '\t' << micros(start - setupStart)
            << '\t' << micros(end - start)
            << '\t' << micros(population.firstFeasible - start)
            << '\t' << solver.repairCalls + population.repairCalls << '\n';
        return 0;
    } catch (const std::string &e) {
        std::cerr << e << '\n';
    } catch (const std::exception &e) {
        std::cerr << e.what() << '\n';
    }
    return 2;
}
