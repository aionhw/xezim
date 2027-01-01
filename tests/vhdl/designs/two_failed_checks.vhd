-- Both operands of the addition fail their check (IEEE 1076-2008 §9.2.7:
-- the right operand of "/" and of "mod" must not be zero). The first error
-- ends the run, so one message is printed, whichever operand comes first.
entity two_failed_checks is
end entity;

architecture test of two_failed_checks is
  signal zero : integer := 0;
begin
  process
    variable a : integer := 7;
  begin
    wait for 1 ns;
    report "before";
    a := (a / zero) + (a mod zero);
    report "after " & integer'image(a);
    wait;
  end process;
end architecture;
