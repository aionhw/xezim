-- A function that returns an array sized by its argument (§4.2.1, §5.3.2.2),
-- called by a process that itself holds only arrays of static size. The
-- array goes from one call to the next: the result's bounds are checked
-- against the variable's (§9.3.5, §10.6.2.1) and its elements arrive.
library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;

entity array_between_calls is
end entity;

architecture test of array_between_calls is
  function draw(count : integer; seed : natural) return std_ulogic_vector is
    variable low, high : std_ulogic_vector(31 downto 0);
    variable both : std_ulogic_vector(63 downto 0);
  begin
    low := std_ulogic_vector(to_unsigned(seed, 32));
    high := not low;
    if count <= 32 then
      both := low & high;
    else
      both := high & low;
    end if;
    return both(count - 1 downto 0);
  end function;

  signal clk : std_ulogic := '0';
  signal wide : std_ulogic_vector(63 downto 0);
  signal narrow : std_ulogic_vector(15 downto 0);
begin
  process (clk)
    variable step : natural := 0;
    variable value : std_ulogic_vector(63 downto 0);
    variable part : std_ulogic_vector(15 downto 0);
  begin
    value := draw(64, 16#1234# + step);
    part := draw(16, step);
    wide <= value;
    narrow <= part;
    step := step + 1;
  end process;

  process
  begin
    wait for 1 ns;
    report "first " & to_hstring(wide) & " " & to_hstring(narrow);
    for i in 1 to 40 loop
      clk <= not clk;
      wait for 1 ns;
    end loop;
    report "last " & to_hstring(wide) & " " & to_hstring(narrow);
    wait;
  end process;
end architecture;
