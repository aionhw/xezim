-- Processes and functions on scalars and on arrays of static size, beside
-- one on an array sized by its actual.
library ieee;
use ieee.std_logic_1164.all;

entity plain_functions is
end entity;

architecture test of plain_functions is
  subtype word is std_ulogic_vector(15 downto 0);
  type integers is array (natural range <>) of integer;

  function ones(v : word) return natural is
    variable n : natural := 0;
  begin
    for i in v'range loop
      if v(i) = '1' then
        n := n + 1;
      end if;
    end loop;
    return n;
  end function;

  function total(v : integers) return integer is
    variable t : integer := 0;
  begin
    for i in v'range loop
      t := t + v(i);
    end loop;
    return t;
  end function;

  signal clk : std_ulogic := '0';
  signal lfsr : word := x"ACE1";
  signal turned : word := (others => '0');
  signal sum : natural := 0;
begin
  process (clk)
    variable next_value : word;
  begin
    if rising_edge(clk) then
      for i in 1 to 15 loop
        next_value(i - 1) := lfsr(i);
      end loop;
      next_value(15) := lfsr(0) xor lfsr(2) xor lfsr(3) xor lfsr(5);
      lfsr <= next_value;
      for i in word'range loop
        turned(15 - i) <= next_value(i);
      end loop;
      sum <= sum + ones(next_value);
    end if;
  end process;

  process
    variable seen : integer := 0;
  begin
    for i in 1 to 100 loop
      clk <= '1';
      wait for 1 ns;
      clk <= '0';
      wait for 1 ns;
      seen := total((seen, i, ones(lfsr)));
    end loop;
    report to_hstring(lfsr) & " " & to_hstring(turned) & " " & integer'image(sum) & " " & integer'image(seen);
    wait;
  end process;
end architecture;
